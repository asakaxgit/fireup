//! Cloud Firestore Security Rules for `fireup local` — the control plane.
//!
//! This is the foundation the rules evaluator is built on: somewhere to put a
//! ruleset, a way to load one, and a reading of who is calling. It does **not**
//! enforce anything yet. A loaded ruleset is stored and reported, and every
//! request is still served, exactly as before; the startup log and the load
//! response both say so, so nobody mistakes a loaded file for a protected
//! database.
//!
//! * [`RulesEngine`] holds one ruleset per project. A project with none is
//!   **open** — every request is served — which is the documented behaviour of
//!   a local Firestore that has not been given a rules file.
//! * [`http`] serves `PUT /emulator/v1/projects/{p}:securityRules`, the request
//!   the open-source (Apache-2.0) `@firebase/rules-unit-testing` client's
//!   `loadFirestoreRules` sends, plus a Fireup-local `GET` of the same path.
//! * [`request_auth`] reads the caller out of gRPC metadata, which is what
//!   `request.auth` will be built from.
//!
//! Rules are keyed by project because the Firestore surface is: it answers for
//! whatever project a document name carries, so a test suite that loads rules
//! for `demo-a` must not change what `demo-b` sees.
//!
//! Sources are public only — the Security Rules documentation and the
//! open-source client libraries. See `docs/licenses/FIREBASE_GCP_LOCAL.md`.

pub mod http;
pub mod request_auth;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use serde_json::Value as Json;

pub use request_auth::{CredentialError, RequestAuth, UserAuth};

/// The rules handle every service shares.
pub type SharedRules = Arc<RulesEngine>;

/// One source file of a ruleset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesFile {
    /// The name the loader gave the file, if any. `loadFirestoreRules` sends
    /// none; `--rules-file` records the path it read.
    pub name: Option<String>,
    pub content: String,
}

/// A loaded ruleset: the source files exactly as they were given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ruleset {
    files: Vec<RulesFile>,
}

impl Ruleset {
    /// A ruleset of `files`, refused if it has nothing in it.
    ///
    /// An empty ruleset is refused rather than stored, because "no rules" and
    /// "an empty rules file" must not be confused: the first is open, the
    /// second — once rules are enforced — would deny everything.
    pub fn new(files: Vec<RulesFile>) -> Result<Self, String> {
        if files.is_empty() {
            return Err("rules.files must contain at least one file".to_string());
        }
        if let Some(index) = files.iter().position(|file| file.content.trim().is_empty()) {
            return Err(format!("rules.files[{index}].content is empty"));
        }
        Ok(Self { files })
    }

    /// A ruleset of one unnamed file, which is what a test suite loads.
    pub fn from_source(content: impl Into<String>) -> Result<Self, String> {
        Self::new(vec![RulesFile {
            name: None,
            content: content.into(),
        }])
    }

    /// Read the body `loadFirestoreRules` sends:
    /// `{ "rules": { "files": [{ "content": "<text>" }] } }`.
    ///
    /// A file may also carry a `name`, which the public Firebase Rules API's
    /// `Source.files[]` does. Any other field is ignored rather than refused, so
    /// a client that sends more than this does not fail to load.
    pub fn from_request_body(body: &[u8]) -> Result<Self, String> {
        if body.iter().all(u8::is_ascii_whitespace) {
            return Err(
                "the request has no body; send {\"rules\":{\"files\":[{\"content\":\"...\"}]}}"
                    .to_string(),
            );
        }
        let body: Json = serde_json::from_slice(body)
            .map_err(|error| format!("the request body is not JSON: {error}"))?;
        let files = body
            .get("rules")
            .ok_or("the request body has no \"rules\" object")?
            .get("files")
            .and_then(Json::as_array)
            .ok_or("rules.files must be an array")?;

        let files = files
            .iter()
            .enumerate()
            .map(|(index, file)| {
                let content = file
                    .get("content")
                    .and_then(Json::as_str)
                    .ok_or(format!("rules.files[{index}].content must be a string"))?;
                let name = match file.get("name") {
                    None | Some(Json::Null) => None,
                    Some(Json::String(name)) => Some(name.clone()),
                    Some(_) => return Err(format!("rules.files[{index}].name must be a string")),
                };
                Ok(RulesFile {
                    name,
                    content: content.to_string(),
                })
            })
            .collect::<Result<Vec<_>, String>>()?;

        Self::new(files)
    }

    pub fn files(&self) -> &[RulesFile] {
        &self.files
    }

    /// Total source size in bytes, for reporting.
    pub fn source_bytes(&self) -> usize {
        self.files.iter().map(|file| file.content.len()).sum()
    }
}

/// Every project's ruleset.
///
/// The lock is a plain `std` one: it is only held to swap or clone an `Arc`,
/// never across an `.await`.
#[derive(Debug, Default)]
pub struct RulesEngine {
    rulesets: RwLock<HashMap<String, Arc<Ruleset>>>,
}

impl RulesEngine {
    /// An engine with no rules for any project: everything is open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether loaded rules are evaluated against requests.
    ///
    /// `false` until the evaluator lands. Reported by the load response and by
    /// discovery so a client can tell "loaded" from "enforced".
    pub const fn enforces(&self) -> bool {
        false
    }

    /// Replace `project`'s ruleset. The previous one, if any, is discarded
    /// whole: a load is a replacement, never a merge.
    pub fn load(&self, project: &str, ruleset: Ruleset) {
        self.write().insert(project.to_string(), Arc::new(ruleset));
    }

    /// `project`'s current ruleset, or `None` when it is open.
    pub fn ruleset(&self, project: &str) -> Option<Arc<Ruleset>> {
        self.read().get(project).cloned()
    }

    /// Whether every request to `project` is served without consulting rules.
    pub fn is_open(&self, project: &str) -> bool {
        !self.enforces() || self.ruleset(project).is_none()
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, HashMap<String, Arc<Ruleset>>> {
        // A poisoned lock means a panic while swapping an `Arc` in, which
        // cannot leave the map half-written; the data is still sound.
        self.rulesets
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, HashMap<String, Arc<Ruleset>>> {
        self.rulesets
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: &str = "rules_version = '2';\n\
                        service cloud.firestore {\n  match /{document=**} {\n    \
                        allow read, write: if true;\n  }\n}\n";

    #[test]
    fn a_new_engine_is_open_for_every_project() {
        let engine = RulesEngine::new();
        assert!(engine.ruleset("demo").is_none());
        assert!(engine.is_open("demo"));
    }

    #[test]
    fn a_load_replaces_the_previous_ruleset_and_touches_no_other_project() {
        let engine = RulesEngine::new();
        engine.load("demo", Ruleset::from_source(OPEN).expect("ruleset"));
        let replacement = OPEN.replace("if true", "if false");
        engine.load(
            "demo",
            Ruleset::from_source(replacement.clone()).expect("ruleset"),
        );

        let loaded = engine.ruleset("demo").expect("demo has rules");
        assert_eq!(loaded.files().len(), 1);
        assert_eq!(loaded.files()[0].content, replacement);
        assert!(engine.ruleset("other").is_none(), "rules are per project");
    }

    #[test]
    fn loaded_rules_are_not_enforced_yet() {
        // Until the evaluator lands, loading rules must not change what is
        // served — the acceptance bar for the control plane on its own.
        let engine = RulesEngine::new();
        engine.load("demo", Ruleset::from_source(OPEN).expect("ruleset"));
        assert!(!engine.enforces());
        assert!(engine.is_open("demo"));
    }

    #[test]
    fn the_rules_unit_testing_body_is_read() {
        let body = serde_json::json!({ "rules": { "files": [{ "content": OPEN }] } });
        let ruleset =
            Ruleset::from_request_body(body.to_string().as_bytes()).expect("a valid body");
        assert_eq!(
            ruleset.files(),
            [RulesFile {
                name: None,
                content: OPEN.to_string()
            }]
        );
        assert_eq!(ruleset.source_bytes(), OPEN.len());
    }

    #[test]
    fn a_named_file_keeps_its_name() {
        let body = br#"{"rules":{"files":[{"name":"firestore.rules","content":"x"}]}}"#;
        let ruleset = Ruleset::from_request_body(body).expect("a valid body");
        assert_eq!(ruleset.files()[0].name.as_deref(), Some("firestore.rules"));
    }

    #[test]
    fn bodies_without_rules_are_refused_with_a_reason() {
        for (body, expected) in [
            (&b""[..], "no body"),
            (&b"  \n"[..], "no body"),
            (&b"rules_version = '2';"[..], "not JSON"),
            (&b"{}"[..], "\"rules\""),
            (&br#"{"rules":{}}"#[..], "rules.files"),
            (&br#"{"rules":{"files":[]}}"#[..], "at least one file"),
            (
                &br#"{"rules":{"files":[{}]}}"#[..],
                "content must be a string",
            ),
            (
                &br#"{"rules":{"files":[{"content":" "}]}}"#[..],
                "content is empty",
            ),
            (
                &br#"{"rules":{"files":[{"content":"x","name":3}]}}"#[..],
                "name must be",
            ),
        ] {
            let error = Ruleset::from_request_body(body).expect_err(&format!(
                "{:?} must be refused",
                String::from_utf8_lossy(body)
            ));
            assert!(
                error.contains(expected),
                "{error:?} should mention {expected:?}"
            );
        }
    }
}
