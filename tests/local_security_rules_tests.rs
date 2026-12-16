//! `fireup local` Security Rules control plane, over a real socket.
//!
//! The request here is byte-for-byte the shape the open-source
//! `@firebase/rules-unit-testing` client's `loadFirestoreRules` sends: a `PUT`
//! of `{"rules":{"files":[{"content":...}]}}` with the text/plain content type
//! `fetch` gives a string body. The unit tests in `src/local/rules/` cover the
//! handler; this file proves the wire, startup loading, and that a loaded
//! ruleset reaches the Firestore surface. What rules allow and deny is covered
//! by `local_security_rules_enforcement_tests.rs`.

use std::net::SocketAddr;

use fireup::local;
use fireup::protos::google::firestore::v1::{
    firestore_client::FirestoreClient, value::ValueType, CreateDocumentRequest, Document,
    GetDocumentRequest, Value,
};
use serde_json::{json, Value as Json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const PROJECT: &str = "fireup-rules-test";

/// Denies every end-user request.
const DENY_ALL: &str = "rules_version = '2';\n\
                        service cloud.firestore {\n  match /databases/{database}/documents {\n    \
                        match /{document=**} {\n      allow read, write: if false;\n    }\n  }\n}\n";

async fn start(config: local::LocalConfig) -> local::RunningServer {
    local::spawn(config).await.expect("server binds")
}

fn config() -> local::LocalConfig {
    local::LocalConfig::in_memory("127.0.0.1:0".parse().expect("valid bind address"))
        .with_project_id(PROJECT)
}

fn rules_path(project: &str) -> String {
    format!("/emulator/v1/projects/{project}:securityRules")
}

fn rules_body(content: &str) -> String {
    json!({ "rules": { "files": [{ "content": content }] } }).to_string()
}

/// Send one request the way `fetch` does for a string body, and read the
/// status and JSON body back.
async fn send(addr: SocketAddr, method: &str, path: &str, body: &str) -> (u16, Json) {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    let request = format!(
        "{method} {path} HTTP/1.1\r\n\
         Host: {addr}\r\n\
         Content-Type: text/plain;charset=UTF-8\r\n\
         Content-Length: {length}\r\n\
         \r\n\
         {body}",
        length = body.len(),
    );
    stream.write_all(request.as_bytes()).await.expect("write");
    stream.flush().await.expect("flush");

    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.expect("read");
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .unwrap_or_else(|| panic!("malformed response: {raw:?}"));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status code in {head:?}"));
    let body = serde_json::from_str(body)
        .unwrap_or_else(|error| panic!("body is not JSON ({error}): {body:?}"));
    (status, body)
}

#[tokio::test]
async fn load_firestore_rules_request_is_accepted_and_replaces() {
    let server = start(config()).await;

    let (status, body) = send(
        server.addr,
        "PUT",
        &rules_path(PROJECT),
        &rules_body(DENY_ALL),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["enforced"], true);
    assert_eq!(
        server.rules.ruleset(PROJECT).expect("loaded").files()[0].content,
        DENY_ALL
    );

    let replacement = DENY_ALL.replace("if false", "if true");
    let (status, _) = send(
        server.addr,
        "PUT",
        &rules_path(PROJECT),
        &rules_body(&replacement),
    )
    .await;
    assert_eq!(status, 200);
    let (status, body) = send(server.addr, "GET", &rules_path(PROJECT), "").await;
    assert_eq!(status, 200);
    assert_eq!(body["rules"]["files"][0]["content"], replacement.as_str());

    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_load_without_a_body_is_a_4xx_and_another_project_stays_open() {
    let server = start(config()).await;

    let (status, body) = send(server.addr, "PUT", &rules_path(PROJECT), "").await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"]["status"], "INVALID_ARGUMENT");
    assert!(server.rules.ruleset(PROJECT).is_none());

    // The Firestore surface answers for any project, so rules are per project:
    // loading them for one leaves the configured one open.
    let (status, _) = send(
        server.addr,
        "PUT",
        &rules_path("demo-other"),
        &rules_body(DENY_ALL),
    )
    .await;
    assert_eq!(status, 200);
    assert!(server.rules.ruleset("demo-other").is_some());
    assert!(server.rules.is_open(PROJECT));

    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn loaded_rules_deny_end_users_and_not_a_server_client() {
    let server = start(config()).await;
    let (status, _) = send(
        server.addr,
        "PUT",
        &rules_path(PROJECT),
        &rules_body(DENY_ALL),
    )
    .await;
    assert_eq!(status, 200);

    let mut client = FirestoreClient::connect(format!("http://{}", server.addr))
        .await
        .expect("client connects");
    let root = format!("projects/{PROJECT}/databases/(default)/documents");
    let name = Value {
        value_type: Some(ValueType::StringValue("Alice".into())),
    };
    let create = CreateDocumentRequest {
        parent: root.clone(),
        collection_id: "users".into(),
        document_id: "alice".into(),
        document: Some(Document {
            fields: [("name".to_string(), name.clone())].into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let denied = client
        .create_document(create.clone())
        .await
        .expect_err("a signed-out create is denied");
    assert_eq!(denied.code(), tonic::Code::PermissionDenied, "{denied:?}");

    let mut as_owner = tonic::Request::new(create);
    as_owner
        .metadata_mut()
        .insert("authorization", "Bearer owner".parse().expect("ascii"));
    client
        .create_document(as_owner)
        .await
        .expect("served: a server client library bypasses rules");
    let mut as_owner = tonic::Request::new(GetDocumentRequest {
        name: format!("{root}/users/alice"),
        ..Default::default()
    });
    as_owner
        .metadata_mut()
        .insert("authorization", "Bearer owner".parse().expect("ascii"));
    let fetched = client
        .get_document(as_owner)
        .await
        .expect("served")
        .into_inner();
    assert_eq!(fetched.fields["name"], name);

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn rules_file_is_loaded_at_startup_for_the_configured_project() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("firestore.rules");
    std::fs::write(&path, DENY_ALL).expect("write rules");

    let mut config = config();
    config.rules_file = Some(path.clone());
    let server = start(config).await;

    let loaded = server.rules.ruleset(PROJECT).expect("loaded at startup");
    assert_eq!(loaded.files()[0].content, DENY_ALL);
    assert_eq!(
        loaded.files()[0].name.as_deref(),
        Some(path.to_str().expect("utf8"))
    );

    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn an_unreadable_empty_or_broken_rules_file_stops_startup() {
    let dir = tempfile::tempdir().expect("tempdir");

    let mut missing = config();
    missing.rules_file = Some(dir.path().join("absent.rules"));
    let error = local::spawn(missing)
        .await
        .err()
        .expect("a missing file is fatal");
    assert!(format!("{error:#}").contains("--rules-file"), "{error:#}");

    let empty = dir.path().join("empty.rules");
    std::fs::write(&empty, "\n").expect("write");
    let mut blank = config();
    blank.rules_file = Some(empty);
    let error = local::spawn(blank)
        .await
        .err()
        .expect("an empty file is fatal");
    assert!(format!("{error:#}").contains("empty"), "{error:#}");

    let broken = dir.path().join("broken.rules");
    std::fs::write(&broken, DENY_ALL.replace("allow read", "allow reed")).expect("write");
    let mut typo = config();
    typo.rules_file = Some(broken.clone());
    let error = local::spawn(typo)
        .await
        .err()
        .expect("a file that does not parse is fatal");
    let message = format!("{error:#}");
    assert!(
        message.contains(&format!("{}:5:13: unknown method `reed`", broken.display())),
        "{message}"
    );
}

#[tokio::test]
async fn rules_that_do_not_parse_are_refused_and_the_old_rules_stay() {
    let server = start(config()).await;
    let path = rules_path(PROJECT);
    assert_eq!(
        send(server.addr, "PUT", &path, &rules_body(DENY_ALL))
            .await
            .0,
        200
    );

    let broken = DENY_ALL.replace("if false", "if (false");
    let (status, body) = send(server.addr, "PUT", &path, &rules_body(&broken)).await;
    assert_eq!(status, 400, "{body}");
    let message = body["error"]["message"].as_str().expect("message");
    assert!(message.starts_with("rules.files[0]:"), "{message}");
    assert!(message.contains("does not close the `(`"), "{message}");
    assert_eq!(
        server.rules.ruleset(PROJECT).expect("still loaded").files()[0].content,
        DENY_ALL,
        "a refused load must not replace what was there"
    );

    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn without_firestore_the_rules_path_says_it_is_disabled() {
    let server = start(config().with_only(local::Service::Auth)).await;

    let (status, body) = send(
        server.addr,
        "PUT",
        &rules_path(PROJECT),
        &rules_body(DENY_ALL),
    )
    .await;
    assert_eq!(status, 404, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("--enable firestore")),
        "{body}"
    );

    server.shutdown().await.expect("shutdown");
}
