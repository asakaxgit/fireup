//! `/emulator/v1/projects/{p}:securityRules` — load and read a ruleset.
//!
//! | Method | Purpose |
//! |---|---|
//! | `PUT` | replace project `p`'s ruleset |
//! | `GET` | read it back — Fireup-local, for debugging |
//!
//! `PUT` takes `{ "rules": { "files": [{ "content": "<text>" }] } }`, the body
//! the open-source (Apache-2.0) `@firebase/rules-unit-testing` client's
//! `loadFirestoreRules` sends. That client checks only that the status is a
//! success and reports the response text otherwise, so the success body is
//! Fireup's own and errors say what was wrong in plain words.
//!
//! `GET` is not a documented emulator endpoint. It answers in the same shape
//! `PUT` accepts, so what it returns can be sent straight back.

use serde_json::{json, Value as Json};

use super::{RulesEngine, Ruleset};

const PREFIX: &str = "/emulator/v1/projects/";
const SUFFIX: &str = ":securityRules";

/// Whether `path` is a rules control path, and for which project.
///
/// Matched before the auth surface, which owns the rest of `/emulator/`. The
/// project may be empty here — [`route`] refuses that with a reason, which is
/// more useful than an auth-shaped 404.
pub fn project_of(path: &str) -> Option<&str> {
    path.strip_prefix(PREFIX)?
        .strip_suffix(SUFFIX)
        .filter(|project| !project.contains('/'))
}

/// The path for `project`, for discovery and messages.
pub fn path_for(project: &str) -> String {
    format!("{PREFIX}{project}{SUFFIX}")
}

/// Answer a rules control request for `project`.
///
/// `rules` is `None` when the Firestore service is disabled, in which case
/// there is nothing for rules to apply to and the path says so.
pub fn route(method: &str, project: &str, body: &[u8], rules: Option<&RulesEngine>) -> (u16, Json) {
    let Some(rules) = rules else {
        return error(
            404,
            "NOT_FOUND",
            "the firestore service is not enabled, so there are no rules to load; \
             start fireup local with --enable firestore",
        );
    };
    if project.trim().is_empty() {
        return error(
            400,
            "INVALID_ARGUMENT",
            &format!("no project id in the path; use {}", path_for("{projectId}")),
        );
    }

    match method {
        "PUT" => match Ruleset::from_request_body(body) {
            Ok(ruleset) => {
                let response = json!({
                    "projectId": project,
                    "files": ruleset.files().len(),
                    "sourceBytes": ruleset.source_bytes(),
                    "enforced": rules.enforces(),
                });
                rules.load(project, ruleset);
                tracing::info!(
                    project,
                    enforced = rules.enforces(),
                    "loaded Firestore security rules"
                );
                if !rules.enforces() {
                    tracing::warn!(
                        project,
                        "security rules are stored but not yet evaluated; every request is \
                         still served"
                    );
                }
                (200, response)
            }
            Err(reason) => error(400, "INVALID_ARGUMENT", &reason),
        },
        "GET" | "HEAD" => {
            let loaded = rules.ruleset(project).map(|ruleset| {
                let files = ruleset
                    .files()
                    .iter()
                    .map(|file| {
                        let mut entry = serde_json::Map::new();
                        if let Some(name) = &file.name {
                            entry.insert("name".into(), Json::from(name.clone()));
                        }
                        entry.insert("content".into(), Json::from(file.content.clone()));
                        Json::Object(entry)
                    })
                    .collect::<Vec<_>>();
                json!({ "files": files })
            });
            (
                200,
                json!({
                    "projectId": project,
                    "rules": loaded,
                    "enforced": rules.enforces(),
                }),
            )
        }
        _ => error(
            405,
            "METHOD_NOT_ALLOWED",
            &format!(
                "{method} is not supported on {}; use PUT to load rules or GET to read them",
                path_for(project)
            ),
        ),
    }
}

/// The error envelope Google REST APIs use: `{"error":{code,message,status}}`.
fn error(code: u16, status: &str, message: &str) -> (u16, Json) {
    (
        code,
        json!({ "error": { "code": code, "message": message, "status": status } }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: &str = "rules_version = '2';\nservice cloud.firestore {}\n";

    fn body(content: &str) -> Vec<u8> {
        json!({ "rules": { "files": [{ "content": content }] } })
            .to_string()
            .into_bytes()
    }

    #[test]
    fn only_the_security_rules_path_is_claimed() {
        assert_eq!(
            project_of("/emulator/v1/projects/demo:securityRules"),
            Some("demo")
        );
        assert_eq!(project_of("/emulator/v1/projects/:securityRules"), Some(""));
        // The auth surface's control paths stay with it.
        assert_eq!(project_of("/emulator/v1/projects/demo/oobCodes"), None);
        assert_eq!(project_of("/emulator/v1/projects/demo/accounts"), None);
        assert_eq!(project_of("/emulator/v1/projects/a/b:securityRules"), None);
        assert_eq!(project_of("/v1/projects/demo:securityRules"), None);
        assert_eq!(path_for("demo"), "/emulator/v1/projects/demo:securityRules");
    }

    #[test]
    fn put_loads_and_a_second_put_replaces() {
        let rules = RulesEngine::new();

        let (status, response) = route("PUT", "demo", &body(RULES), Some(&rules));
        assert_eq!(status, 200, "{response}");
        assert_eq!(response["projectId"], "demo");
        assert_eq!(response["files"], 1);
        assert_eq!(response["sourceBytes"], RULES.len());
        assert_eq!(response["enforced"], false);

        let replacement = format!("{RULES}// replaced\n");
        let (status, _) = route("PUT", "demo", &body(&replacement), Some(&rules));
        assert_eq!(status, 200);
        let loaded = rules.ruleset("demo").expect("loaded");
        assert_eq!(loaded.files()[0].content, replacement);
    }

    #[test]
    fn get_reads_back_what_put_accepts() {
        let rules = RulesEngine::new();

        let (status, response) = route("GET", "demo", b"", Some(&rules));
        assert_eq!(status, 200);
        assert_eq!(response["rules"], Json::Null, "no rules loaded means open");

        route("PUT", "demo", &body(RULES), Some(&rules));
        let (_, response) = route("GET", "demo", b"", Some(&rules));
        assert_eq!(response["rules"]["files"][0]["content"], RULES);
        assert!(response["rules"]["files"][0].get("name").is_none());

        // Round trip: the read is itself a valid load.
        let echoed = json!({ "rules": response["rules"] }).to_string();
        assert_eq!(route("PUT", "demo", echoed.as_bytes(), Some(&rules)).0, 200);
    }

    #[test]
    fn a_put_without_a_body_is_a_400_and_keeps_the_old_rules() {
        let rules = RulesEngine::new();
        route("PUT", "demo", &body(RULES), Some(&rules));

        for bad in [&b""[..], &b"{}"[..], &b"not json"[..]] {
            let (status, response) = route("PUT", "demo", bad, Some(&rules));
            assert_eq!(status, 400, "{response}");
            assert_eq!(response["error"]["status"], "INVALID_ARGUMENT");
            assert!(response["error"]["message"]
                .as_str()
                .is_some_and(|m| !m.is_empty()));
        }
        assert_eq!(
            rules.ruleset("demo").expect("still loaded").files()[0].content,
            RULES,
            "a refused load must not clear what was there"
        );
    }

    #[test]
    fn rules_for_one_project_leave_another_open() {
        let rules = RulesEngine::new();
        route("PUT", "demo-a", &body(RULES), Some(&rules));

        let (status, response) = route("GET", "demo-b", b"", Some(&rules));
        assert_eq!(status, 200);
        assert_eq!(response["rules"], Json::Null);
        assert!(rules.ruleset("demo-b").is_none());
    }

    #[test]
    fn an_empty_project_is_refused() {
        let rules = RulesEngine::new();
        let (status, response) = route("PUT", "", &body(RULES), Some(&rules));
        assert_eq!(status, 400, "{response}");
        assert!(rules.ruleset("").is_none());
    }

    #[test]
    fn other_methods_are_refused() {
        let rules = RulesEngine::new();
        for method in ["POST", "DELETE", "PATCH"] {
            let (status, _) = route(method, "demo", &body(RULES), Some(&rules));
            assert_eq!(status, 405, "{method}");
        }
        assert!(rules.ruleset("demo").is_none());
    }

    #[test]
    fn without_firestore_the_path_says_so() {
        let (status, response) = route("PUT", "demo", &body(RULES), None);
        assert_eq!(status, 404);
        let message = response["error"]["message"].as_str().expect("message");
        assert!(message.contains("--enable firestore"), "{message}");
    }
}
