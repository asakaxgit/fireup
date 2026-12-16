//! `fireup local` Security Rules enforcement, over a real socket.
//!
//! Each test loads a ruleset the way `@firebase/rules-unit-testing` does and
//! then drives the Firestore gRPC surface as the three callers the public docs
//! describe: signed out, signed in with an ID token, and a server client
//! library (`Bearer owner`). The ID tokens are unsigned JWTs with the claim set
//! `authenticatedContext` produces.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fireup::local;
use fireup::protos::google::firestore::v1::{
    document_transform::field_transform::{ServerValue, TransformType},
    document_transform::FieldTransform,
    firestore_client::FirestoreClient,
    listen_request::TargetChange as RequestedChange,
    listen_response::ResponseType,
    structured_query::field_filter::Operator,
    structured_query::filter::FilterType,
    structured_query::{CollectionSelector, FieldFilter, FieldReference, Filter},
    target::{DocumentsTarget, TargetType},
    target_change::TargetChangeType,
    value::ValueType,
    write::Operation,
    BatchGetDocumentsRequest, CommitRequest, CreateDocumentRequest, Document, GetDocumentRequest,
    ListCollectionIdsRequest, ListenRequest, RunQueryRequest, StructuredQuery, Target, Value,
    Write,
};
use serde_json::json;
use tokio_stream::wrappers::ReceiverStream;
use tonic::transport::Channel;
use tonic::{Code, Request, Status};

const PROJECT: &str = "fireup-enforcement-test";
const ROOT: &str = "projects/fireup-enforcement-test/databases/(default)/documents";

fn rules(body: &str) -> String {
    format!(
        "rules_version = '2';\nservice cloud.firestore {{\n  \
         match /databases/{{database}}/documents {{\n{body}\n  }}\n}}\n"
    )
}

/// A server with `source` loaded for [`PROJECT`], and a client.
async fn start(source: Option<&str>) -> (local::RunningServer, FirestoreClient<Channel>) {
    let config = local::LocalConfig::in_memory("127.0.0.1:0".parse().expect("bind address"))
        .with_project_id(PROJECT);
    let server = local::spawn(config).await.expect("server binds");
    if let Some(source) = source {
        server.rules.load(
            PROJECT,
            local::Ruleset::from_source(source).expect("the test ruleset parses"),
        );
    }
    let client = FirestoreClient::connect(format!("http://{}", server.addr))
        .await
        .expect("client connects");
    (server, client)
}

/// Who a request is sent as.
#[derive(Clone, Copy)]
enum As<'a> {
    SignedOut,
    User(&'a str),
    /// A user whose token was minted for another project.
    UserOf(&'a str, &'a str),
    Owner,
}

fn id_token(uid: &str, project: &str) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let header = json!({ "alg": "none", "typ": "JWT" });
    let claims = json!({
        "iss": format!("https://securetoken.google.com/{project}"),
        "aud": project,
        "iat": now,
        "exp": now + 3600,
        "auth_time": now,
        "sub": uid,
        "user_id": uid,
        "firebase": { "sign_in_provider": "custom", "identities": {} },
    });
    format!(
        "{}.{}.",
        local::auth::base64url_encode(header.to_string().as_bytes()),
        local::auth::base64url_encode(claims.to_string().as_bytes())
    )
}

fn request<T>(caller: As<'_>, message: T) -> Request<T> {
    let mut request = Request::new(message);
    let authorization = match caller {
        As::SignedOut => return request,
        As::User(uid) => format!("Bearer {}", id_token(uid, PROJECT)),
        As::UserOf(uid, project) => format!("Bearer {}", id_token(uid, project)),
        As::Owner => "Bearer owner".to_string(),
    };
    request.metadata_mut().insert(
        "authorization",
        authorization.parse().expect("ascii metadata"),
    );
    request
}

fn string(text: &str) -> Value {
    Value {
        value_type: Some(ValueType::StringValue(text.to_string())),
    }
}

fn document(path: &str, fields: &[(&str, Value)]) -> Document {
    Document {
        name: format!("{ROOT}/{path}"),
        fields: fields
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect(),
        ..Default::default()
    }
}

fn set(path: &str, fields: &[(&str, Value)]) -> Write {
    Write {
        operation: Some(Operation::Update(document(path, fields))),
        ..Default::default()
    }
}

async fn commit(
    client: &mut FirestoreClient<Channel>,
    caller: As<'_>,
    writes: Vec<Write>,
) -> Result<(), Status> {
    client
        .commit(request(
            caller,
            CommitRequest {
                database: ROOT.trim_end_matches("/documents").to_string(),
                writes,
                ..Default::default()
            },
        ))
        .await
        .map(drop)
}

async fn get(
    client: &mut FirestoreClient<Channel>,
    caller: As<'_>,
    path: &str,
) -> Result<Document, Status> {
    client
        .get_document(request(
            caller,
            GetDocumentRequest {
                name: format!("{ROOT}/{path}"),
                ..Default::default()
            },
        ))
        .await
        .map(tonic::Response::into_inner)
}

/// Run a query on `collection`, optionally `where field == value`, and return
/// the names it found.
async fn query(
    client: &mut FirestoreClient<Channel>,
    caller: As<'_>,
    collection: &str,
    equal: Option<(&str, &str)>,
) -> Result<Vec<String>, Status> {
    let filter = equal.map(|(field, value)| Filter {
        filter_type: Some(FilterType::FieldFilter(FieldFilter {
            field: Some(FieldReference {
                field_path: field.to_string(),
            }),
            op: Operator::Equal as i32,
            value: Some(string(value)),
        })),
    });
    let mut stream = client
        .run_query(request(
            caller,
            RunQueryRequest {
                parent: ROOT.to_string(),
                query_type: Some(
                    fireup::protos::google::firestore::v1::run_query_request::QueryType::StructuredQuery(
                        StructuredQuery {
                            from: vec![CollectionSelector {
                                collection_id: collection.to_string(),
                                all_descendants: false,
                            }],
                            r#where: filter,
                            ..Default::default()
                        },
                    ),
                ),
                ..Default::default()
            },
        ))
        .await?
        .into_inner();
    let mut names = Vec::new();
    while let Some(response) = stream.message().await? {
        if let Some(document) = response.document {
            names.push(document.name);
        }
    }
    Ok(names)
}

fn assert_denied<T: std::fmt::Debug>(result: Result<T, Status>, what: &str) {
    let status = result.expect_err(&format!("{what} must be denied"));
    assert_eq!(status.code(), Code::PermissionDenied, "{what}: {status:?}");
    assert!(
        status
            .message()
            .starts_with("Missing or insufficient permissions."),
        "{what}: {status:?}"
    );
}

#[tokio::test]
async fn without_rules_every_caller_is_served() {
    let (server, mut client) = start(None).await;

    commit(
        &mut client,
        As::SignedOut,
        vec![set("notes/a", &[("x", string("1"))])],
    )
    .await
    .expect("an open project serves a signed-out write");
    get(&mut client, As::SignedOut, "notes/a")
        .await
        .expect("and a signed-out read");

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn signed_in_rules_deny_the_signed_out_and_serve_the_signed_in() {
    let source = rules(
        "    match /{document=**} {\n      allow read, write: if request.auth != null;\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;

    assert_denied(
        commit(
            &mut client,
            As::SignedOut,
            vec![set("notes/a", &[("x", string("1"))])],
        )
        .await,
        "a signed-out write",
    );
    assert!(
        server
            .store
            .get(&format!("{ROOT}/notes/a"))
            .await
            .expect("store read")
            .is_none(),
        "a denied write must leave the store untouched"
    );

    commit(
        &mut client,
        As::User("alice"),
        vec![set("notes/a", &[("x", string("1"))])],
    )
    .await
    .expect("a signed-in write is served");
    assert_denied(
        get(&mut client, As::SignedOut, "notes/a").await,
        "a signed-out read",
    );
    let read = get(&mut client, As::User("alice"), "notes/a")
        .await
        .expect("a signed-in read is served");
    assert_eq!(read.fields["x"], string("1"));

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn owner_only_rules_admit_only_the_owner() {
    let source = rules(
        "    match /users/{userId} {\n      \
         allow read, write: if request.auth.uid == userId;\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;

    commit(
        &mut client,
        As::User("alice"),
        vec![set("users/alice", &[("name", string("Alice"))])],
    )
    .await
    .expect("alice writes her own document");
    assert_denied(
        commit(
            &mut client,
            As::User("alice"),
            vec![set("users/bob", &[("name", string("x"))])],
        )
        .await,
        "alice writing bob's document",
    );
    assert_denied(
        commit(
            &mut client,
            As::SignedOut,
            vec![set("users/alice", &[("name", string("x"))])],
        )
        .await,
        "a signed-out write to alice's document",
    );
    get(&mut client, As::User("alice"), "users/alice")
        .await
        .expect("alice reads her own document");
    assert_denied(
        get(&mut client, As::User("bob"), "users/alice").await,
        "bob reading alice's",
    );
    assert_denied(
        get(&mut client, As::User("alice"), "elsewhere/doc").await,
        "a path no match covers",
    );

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn bearer_owner_from_loopback_bypasses_rules() {
    let source = rules("    match /{document=**} {\n      allow read, write: if false;\n    }");
    let (server, mut client) = start(Some(&source)).await;

    commit(
        &mut client,
        As::Owner,
        vec![set("admin/config", &[("on", string("yes"))])],
    )
    .await
    .expect("a server client library bypasses rules");
    get(&mut client, As::Owner, "admin/config")
        .await
        .expect("and reads past them");
    client
        .list_collection_ids(request(
            As::Owner,
            ListCollectionIdsRequest {
                parent: ROOT.to_string(),
                ..Default::default()
            },
        ))
        .await
        .expect("ListCollectionIds is served to a server client library");

    assert_denied(
        get(&mut client, As::User("alice"), "admin/config").await,
        "an end user",
    );
    assert_denied(
        client
            .list_collection_ids(request(
                As::User("alice"),
                ListCollectionIdsRequest {
                    parent: ROOT.to_string(),
                    ..Default::default()
                },
            ))
            .await,
        "ListCollectionIds from an end user",
    );

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_token_for_another_project_is_unauthenticated() {
    let source = rules("    match /{document=**} {\n      allow read: if true;\n    }");
    let (server, mut client) = start(Some(&source)).await;

    let status = get(&mut client, As::UserOf("alice", "someone-else"), "notes/a")
        .await
        .expect_err("a token for another project");
    assert_eq!(status.code(), Code::Unauthenticated, "{status:?}");

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_denied_write_fails_the_whole_commit() {
    let source = rules(
        "    match /users/{userId} {\n      \
         allow write: if request.auth.uid == userId;\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;

    assert_denied(
        commit(
            &mut client,
            As::User("alice"),
            vec![
                set("users/alice", &[("a", string("1"))]),
                set("users/bob", &[("a", string("1"))]),
            ],
        )
        .await,
        "a batch with one denied write",
    );
    assert!(
        server
            .store
            .get(&format!("{ROOT}/users/alice"))
            .await
            .expect("store read")
            .is_none(),
        "the allowed half of a denied batch must not be applied"
    );

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_query_is_refused_whole_when_any_result_is_denied() {
    let source = rules(
        "    match /notes/{note} {\n      \
         allow list: if resource.data.owner == request.auth.uid;\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;
    commit(
        &mut client,
        As::Owner,
        vec![
            set("notes/one", &[("owner", string("alice"))]),
            set("notes/two", &[("owner", string("bob"))]),
        ],
    )
    .await
    .expect("seeded");

    let mine = query(
        &mut client,
        As::User("alice"),
        "notes",
        Some(("owner", "alice")),
    )
    .await
    .expect("a query the rules allow for every result is served");
    assert_eq!(mine, [format!("{ROOT}/notes/one")]);
    assert_denied(
        query(&mut client, As::User("alice"), "notes", None).await,
        "a query that would return bob's note",
    );

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn get_and_exists_read_other_documents_of_the_database() {
    let source = rules(
        "    function isAdmin() {\n      \
         return exists(/databases/$(database)/documents/admins/$(request.auth.uid));\n    }\n    \
         match /config/{doc} {\n      \
         allow write: if isAdmin();\n      \
         allow read: if get(/databases/$(database)/documents/admins/$(request.auth.uid)).data.level == 'full';\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;
    commit(
        &mut client,
        As::Owner,
        vec![set("admins/alice", &[("level", string("full"))])],
    )
    .await
    .expect("seeded");

    commit(
        &mut client,
        As::User("alice"),
        vec![set("config/site", &[("x", string("1"))])],
    )
    .await
    .expect("an admin writes");
    get(&mut client, As::User("alice"), "config/site")
        .await
        .expect("an admin with level full reads");
    assert_denied(
        commit(
            &mut client,
            As::User("bob"),
            vec![set("config/site", &[("x", string("2"))])],
        )
        .await,
        "a non-admin write",
    );
    // `get()` of a missing document is null, and `.data` of null an error.
    assert_denied(
        get(&mut client, As::User("bob"), "config/site").await,
        "a non-admin read",
    );

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn request_resource_is_the_document_as_the_write_leaves_it() {
    let source = rules(
        "    match /posts/{post} {\n      \
         allow create: if request.resource.data.title is string\n        \
         && request.resource.data.createdAt == request.time;\n      \
         allow update: if request.resource.data.title == resource.data.title;\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;

    let stamped = |path: &str, title: &str| Write {
        operation: Some(Operation::Update(document(
            path,
            &[("title", string(title))],
        ))),
        update_transforms: vec![FieldTransform {
            field_path: "createdAt".into(),
            transform_type: Some(TransformType::SetToServerValue(
                ServerValue::RequestTime as i32,
            )),
        }],
        ..Default::default()
    };
    commit(
        &mut client,
        As::User("alice"),
        vec![stamped("posts/a", "Hello")],
    )
    .await
    .expect("a create stamped with serverTimestamp() equals request.time");
    assert_denied(
        commit(
            &mut client,
            As::User("alice"),
            vec![set("posts/b", &[("title", string("x"))])],
        )
        .await,
        "a create without the timestamp",
    );
    assert_denied(
        commit(
            &mut client,
            As::User("alice"),
            vec![set("posts/a", &[("title", string("Changed"))])],
        )
        .await,
        "an update changing the title",
    );
    // A merge leaves the title alone, so the update rule sees it unchanged.
    commit(
        &mut client,
        As::User("alice"),
        vec![Write {
            operation: Some(Operation::Update(document(
                "posts/a",
                &[("body", string("text"))],
            ))),
            update_mask: Some(fireup::protos::google::firestore::v1::DocumentMask {
                field_paths: vec!["body".into()],
            }),
            ..Default::default()
        }],
    )
    .await
    .expect("a merge that keeps the title is an allowed update");

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn create_document_and_batch_get_are_checked() {
    let source = rules(
        "    match /users/{userId} {\n      \
         allow read, create: if request.auth.uid == userId;\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;

    let create = |uid: &str| CreateDocumentRequest {
        parent: ROOT.to_string(),
        collection_id: "users".into(),
        document_id: uid.to_string(),
        document: Some(Document::default()),
        ..Default::default()
    };
    client
        .create_document(request(As::User("alice"), create("alice")))
        .await
        .expect("alice creates her document");
    assert_denied(
        client
            .create_document(request(As::User("alice"), create("bob")))
            .await,
        "alice creating bob's document",
    );

    let batch = |names: &[&str]| BatchGetDocumentsRequest {
        database: ROOT.trim_end_matches("/documents").to_string(),
        documents: names.iter().map(|path| format!("{ROOT}/{path}")).collect(),
        ..Default::default()
    };
    client
        .batch_get_documents(request(As::User("alice"), batch(&["users/alice"])))
        .await
        .expect("alice batch-reads her own document");
    assert_denied(
        client
            .batch_get_documents(request(
                As::User("alice"),
                batch(&["users/alice", "users/bob"]),
            ))
            .await,
        "a batch read including bob's document",
    );

    drop(client);
    server.shutdown().await.expect("shutdown");
}

#[tokio::test]
async fn a_denied_listen_target_is_removed_with_permission_denied() {
    let source = rules(
        "    match /users/{userId} {\n      \
         allow read: if request.auth.uid == userId;\n    }",
    );
    let (server, mut client) = start(Some(&source)).await;

    let listen = |client: &mut FirestoreClient<Channel>, caller: As<'_>, path: &str| {
        let (requests, inbound) = tokio::sync::mpsc::channel(4);
        let target = ListenRequest {
            database: ROOT.trim_end_matches("/documents").to_string(),
            target_change: Some(RequestedChange::AddTarget(Target {
                target_id: 1,
                target_type: Some(TargetType::Documents(DocumentsTarget {
                    documents: vec![format!("{ROOT}/{path}")],
                })),
                ..Default::default()
            })),
            ..Default::default()
        };
        requests.try_send(target).expect("queued");
        let mut client = client.clone();
        let caller_request = request(caller, ReceiverStream::new(inbound));
        async move {
            let responses = client
                .listen(caller_request)
                .await
                .expect("Listen opens")
                .into_inner();
            (requests, responses)
        }
    };

    let (_keep, mut responses) = listen(&mut client, As::User("alice"), "users/bob").await;
    let removed = loop {
        let response = tokio::time::timeout(Duration::from_secs(5), responses.message())
            .await
            .expect("a response in time")
            .expect("the stream stays healthy")
            .expect("the stream stays open");
        if let Some(ResponseType::TargetChange(change)) = response.response_type {
            if change.target_change_type() == TargetChangeType::Remove {
                break change;
            }
        }
    };
    assert_eq!(removed.target_ids, [1]);
    let cause = removed.cause.expect("a removal carries its cause");
    assert_eq!(cause.code, Code::PermissionDenied as i32, "{cause:?}");

    let (_keep, mut responses) = listen(&mut client, As::User("alice"), "users/alice").await;
    let current = loop {
        let response = tokio::time::timeout(Duration::from_secs(5), responses.message())
            .await
            .expect("a response in time")
            .expect("the stream stays healthy")
            .expect("the stream stays open");
        if let Some(ResponseType::TargetChange(change)) = response.response_type {
            assert_ne!(
                change.target_change_type(),
                TargetChangeType::Remove,
                "alice may watch her own document: {change:?}"
            );
            if change.target_change_type() == TargetChangeType::Current {
                break change;
            }
        }
    };
    assert_eq!(current.target_ids, [1]);

    drop(client);
    server.shutdown().await.expect("shutdown");
}
