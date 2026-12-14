//! `fireup shadow` tests.
//!
//! Each test runs two independent in-memory `fireup local` servers, one as the
//! primary and one as the shadow, with the proxy in front of them, and drives
//! the proxy over real gRPC with the stubs generated from the public
//! `googleapis` protos. Two servers of the same build agree on everything, so a
//! divergence only shows up where a test plants one — and anything that
//! diverges without being planted is a bug in the proxy.

use std::collections::HashMap;
use std::time::Duration;

use fireup::local;
use fireup::protos::google::datastore::v1::datastore_client::DatastoreClient;
use fireup::protos::google::datastore::v1::key::path_element::IdType;
use fireup::protos::google::datastore::v1::key::PathElement;
use fireup::protos::google::datastore::v1::{
    commit_request, mutation, property_transform, read_options, run_query_request,
    BeginTransactionRequest as DsBegin, CommitRequest as DsCommit, Entity, Key, KindExpression,
    LookupRequest, Mutation, PropertyTransform, Query, ReadOptions, RunQueryRequest as DsRunQuery,
    Value as DsValue,
};
use fireup::protos::google::firestore::v1::{
    document_transform::field_transform, document_transform::FieldTransform,
    firestore_client::FirestoreClient, get_document_request, precondition,
    run_query_request::QueryType, structured_query::CollectionSelector, value::ValueType,
    write::Operation, BeginTransactionRequest, CommitRequest, CreateDocumentRequest, Document,
    GetDocumentRequest, ListDocumentsRequest, Precondition, RunQueryRequest, StructuredQuery,
    UpdateDocumentRequest, Value, Write, WriteResult,
};
use fireup::shadow::{self, ShadowConfig, Summary};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tonic::transport::Channel;
use tonic::Code;

const ROOT: &str = "projects/fireup-local/databases/(default)/documents";
const DATABASE: &str = "projects/fireup-local/databases/(default)";
const PROJECT: &str = "fireup-local";

struct Rig {
    primary: local::RunningServer,
    shadow: local::RunningServer,
    proxy: shadow::RunningShadow,
}

impl Rig {
    async fn start() -> Self {
        Self::start_with_shadow_delay(Duration::ZERO).await
    }

    /// A rig whose shadow gets every call `delay` after the primary does, so
    /// every time either side stamps from its clock differs between them.
    async fn start_with_shadow_delay(delay: Duration) -> Self {
        let primary = spawn_local().await;
        let shadow = spawn_local().await;
        let shadow_addr = if delay.is_zero() {
            shadow.addr
        } else {
            delayed(shadow.addr, delay).await
        };
        let proxy = shadow::spawn(ShadowConfig::new(
            "127.0.0.1:0".parse().expect("bind address"),
            primary.addr.to_string(),
            shadow_addr.to_string(),
        ))
        .await
        .expect("proxy binds");
        Self {
            primary,
            shadow,
            proxy,
        }
    }

    async fn firestore(&self) -> FirestoreClient<Channel> {
        firestore_at(self.proxy.addr).await
    }

    async fn datastore(&self) -> DatastoreClient<Channel> {
        DatastoreClient::connect(format!("http://{}", self.proxy.addr))
            .await
            .expect("connect to proxy")
    }

    /// The report once every call so far has been compared.
    async fn summary(&self) -> Summary {
        self.proxy.settled().await;
        self.proxy.report.summary()
    }

    async fn divergences(&self) -> Vec<shadow::Divergence> {
        self.proxy.settled().await;
        self.proxy.report.divergences()
    }

    /// Fail with the divergences themselves rather than just a count.
    async fn assert_no_divergence(&self) {
        let divergences = self.divergences().await;
        assert!(
            divergences.is_empty(),
            "two identical backends diverged:\n{divergences:#?}"
        );
    }

    async fn shutdown(self) {
        self.proxy.shutdown().await.expect("proxy shuts down");
        self.primary.shutdown().await.expect("primary shuts down");
        self.shadow.shutdown().await.expect("shadow shuts down");
    }
}

async fn spawn_local() -> local::RunningServer {
    local::spawn(local::LocalConfig::in_memory(
        "127.0.0.1:0".parse().expect("bind address"),
    ))
    .await
    .expect("local server binds")
}

async fn firestore_at(addr: std::net::SocketAddr) -> FirestoreClient<Channel> {
    FirestoreClient::connect(format!("http://{addr}"))
        .await
        .expect("connect")
}

fn string_value(text: &str) -> Value {
    Value {
        value_type: Some(ValueType::StringValue(text.to_string())),
    }
}

fn create(collection: &str, id: &str, name: &str) -> CreateDocumentRequest {
    CreateDocumentRequest {
        parent: ROOT.to_string(),
        collection_id: collection.to_string(),
        document_id: id.to_string(),
        document: Some(Document {
            fields: HashMap::from([("name".to_string(), string_value(name))]),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn all_of(collection: &str) -> RunQueryRequest {
    RunQueryRequest {
        parent: ROOT.to_string(),
        query_type: Some(QueryType::StructuredQuery(StructuredQuery {
            from: vec![CollectionSelector {
                collection_id: collection.to_string(),
                all_descendants: false,
            }],
            ..Default::default()
        })),
        ..Default::default()
    }
}

async fn query_names(client: &mut FirestoreClient<Channel>, collection: &str) -> Vec<String> {
    let mut stream = client
        .run_query(all_of(collection))
        .await
        .expect("query")
        .into_inner();
    let mut names = Vec::new();
    while let Some(response) = stream.message().await.expect("query stream") {
        if let Some(document) = response.document {
            names.push(document.name);
        }
    }
    names
}

#[tokio::test]
async fn calls_that_agree_are_counted_and_reach_both_backends() {
    let rig = Rig::start().await;
    let mut client = rig.firestore().await;

    client
        .create_document(create("users", "alice", "Alice"))
        .await
        .expect("create");
    client
        .get_document(GetDocumentRequest {
            name: format!("{ROOT}/users/alice"),
            ..Default::default()
        })
        .await
        .expect("get");
    assert_eq!(
        query_names(&mut client, "users").await,
        [format!("{ROOT}/users/alice")]
    );

    rig.assert_no_divergence().await;
    assert_eq!(
        rig.summary().await,
        Summary {
            matched: 3,
            diverged: 0,
            unshadowed: 0
        }
    );

    // The write was mirrored, not just answered.
    let mut shadow = firestore_at(rig.shadow.addr).await;
    assert_eq!(
        query_names(&mut shadow, "users").await,
        [format!("{ROOT}/users/alice")]
    );

    rig.shutdown().await;
}

#[tokio::test]
async fn a_divergence_is_reported_and_the_client_still_gets_the_primary() {
    let rig = Rig::start().await;
    let mut client = rig.firestore().await;
    client
        .create_document(create("users", "alice", "Alice"))
        .await
        .expect("create");

    // Plant a difference: a document only the shadow has.
    firestore_at(rig.shadow.addr)
        .await
        .create_document(create("users", "mallory", "Mallory"))
        .await
        .expect("create on the shadow directly");

    assert_eq!(
        query_names(&mut client, "users").await,
        [format!("{ROOT}/users/alice")],
        "the client must see the primary's answer"
    );

    let divergences = rig.divergences().await;
    assert_eq!(divergences.len(), 1, "{divergences:#?}");
    assert_eq!(
        divergences[0].method,
        "google.firestore.v1.Firestore/RunQuery"
    );
    assert!(divergences[0].shadow.contains("mallory"));
    assert!(!divergences[0].primary.contains("mallory"));

    rig.shutdown().await;
}

#[tokio::test]
async fn a_transaction_runs_on_both_sides_with_each_sides_own_id() {
    let rig = Rig::start().await;
    let mut client = rig.firestore().await;
    client
        .create_document(create("users", "alice", "Alice"))
        .await
        .expect("create");

    // The two backends mint different random ids for the same transaction; the
    // client only ever holds the primary's.
    let transaction = client
        .begin_transaction(BeginTransactionRequest {
            database: DATABASE.to_string(),
            ..Default::default()
        })
        .await
        .expect("begin")
        .into_inner()
        .transaction;

    client
        .get_document(GetDocumentRequest {
            name: format!("{ROOT}/users/alice"),
            consistency_selector: Some(get_document_request::ConsistencySelector::Transaction(
                transaction.clone(),
            )),
            ..Default::default()
        })
        .await
        .expect("read in the transaction");

    client
        .commit(CommitRequest {
            database: DATABASE.to_string(),
            transaction,
            writes: vec![Write {
                operation: Some(Operation::Update(Document {
                    name: format!("{ROOT}/users/bob"),
                    fields: HashMap::from([("name".to_string(), string_value("Bob"))]),
                    ..Default::default()
                })),
                ..Default::default()
            }],
            ..Default::default()
        })
        .await
        .expect("commit");

    rig.assert_no_divergence().await;
    let mut shadow = firestore_at(rig.shadow.addr).await;
    assert_eq!(
        query_names(&mut shadow, "users").await.len(),
        2,
        "the transaction committed on the shadow too"
    );

    rig.shutdown().await;
}

#[tokio::test]
async fn paging_through_a_listing_agrees_page_by_page() {
    let rig = Rig::start().await;
    let mut client = rig.firestore().await;
    for id in ["a", "b", "c"] {
        client
            .create_document(create("letters", id, id))
            .await
            .expect("create");
    }

    let mut page_token = String::new();
    let mut seen = 0;
    loop {
        let page = client
            .list_documents(ListDocumentsRequest {
                parent: ROOT.to_string(),
                collection_id: "letters".to_string(),
                page_size: 1,
                page_token: page_token.clone(),
                ..Default::default()
            })
            .await
            .expect("list")
            .into_inner();
        seen += page.documents.len();
        if page.next_page_token.is_empty() {
            break;
        }
        page_token = page.next_page_token;
    }

    assert_eq!(seen, 3);
    rig.assert_no_divergence().await;
    rig.shutdown().await;
}

#[tokio::test]
async fn a_shadow_that_is_down_never_fails_the_client() {
    let primary = spawn_local().await;
    // A port that was free a moment ago and has nothing listening on it now.
    let unreachable = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind")
        .local_addr()
        .expect("addr");

    let mut config = ShadowConfig::new(
        "127.0.0.1:0".parse().expect("bind address"),
        primary.addr.to_string(),
        unreachable.to_string(),
    );
    config.shadow_timeout = Duration::from_secs(5);
    let proxy = shadow::spawn(config).await.expect("proxy binds");

    let mut client = firestore_at(proxy.addr).await;
    client
        .create_document(create("users", "alice", "Alice"))
        .await
        .expect("the primary's answer, whatever the shadow did");

    proxy.settled().await;
    let divergences = proxy.report.divergences();
    assert_eq!(divergences.len(), 1, "{divergences:#?}");
    assert!(
        divergences[0].shadow.starts_with("Unavailable"),
        "{:?}",
        divergences[0].shadow
    );

    proxy.shutdown().await.expect("proxy shuts down");
    primary.shutdown().await.expect("primary shuts down");
}

#[tokio::test]
async fn a_shadow_error_is_compared_by_code() {
    let rig = Rig::start().await;
    let mut client = rig.firestore().await;

    // NOT_FOUND on both sides, with whatever wording each chose: a match.
    let missing = client
        .get_document(GetDocumentRequest {
            name: format!("{ROOT}/users/nobody"),
            ..Default::default()
        })
        .await
        .expect_err("no such document");
    assert_eq!(missing.code(), Code::NotFound);

    rig.assert_no_divergence().await;
    assert_eq!(rig.summary().await.matched, 1);
    rig.shutdown().await;
}

fn task_key(name: &str) -> Key {
    Key {
        partition_id: None,
        path: vec![PathElement {
            kind: "Task".to_string(),
            id_type: Some(IdType::Name(name.to_string())),
        }],
    }
}

fn upsert(name: &str) -> Mutation {
    Mutation {
        operation: Some(mutation::Operation::Upsert(Entity {
            key: Some(task_key(name)),
            properties: HashMap::from([(
                "done".to_string(),
                DsValue {
                    value_type: Some(
                        fireup::protos::google::datastore::v1::value::ValueType::BooleanValue(
                            false,
                        ),
                    ),
                    ..Default::default()
                },
            )]),
        })),
        ..Default::default()
    }
}

#[tokio::test]
async fn datastore_transactions_and_cursor_paging_agree() {
    let rig = Rig::start().await;
    let mut client = rig.datastore().await;

    client
        .commit(DsCommit {
            project_id: PROJECT.to_string(),
            mode: commit_request::Mode::NonTransactional as i32,
            mutations: ["a", "b", "c"].into_iter().map(upsert).collect(),
            ..Default::default()
        })
        .await
        .expect("seed");

    // A read-write transaction: lookup inside it, then commit with it.
    let transaction = client
        .begin_transaction(DsBegin {
            project_id: PROJECT.to_string(),
            ..Default::default()
        })
        .await
        .expect("begin")
        .into_inner()
        .transaction;
    client
        .lookup(LookupRequest {
            project_id: PROJECT.to_string(),
            keys: vec![task_key("a"), task_key("missing")],
            read_options: Some(ReadOptions {
                consistency_type: Some(read_options::ConsistencyType::Transaction(
                    transaction.clone(),
                )),
            }),
            ..Default::default()
        })
        .await
        .expect("lookup in the transaction");
    client
        .commit(DsCommit {
            project_id: PROJECT.to_string(),
            mode: commit_request::Mode::Transactional as i32,
            transaction_selector: Some(commit_request::TransactionSelector::Transaction(
                transaction,
            )),
            mutations: vec![upsert("d")],
            ..Default::default()
        })
        .await
        .expect("commit the transaction");

    // Page through the kind one entity at a time, handing back each end cursor.
    let mut start_cursor = Vec::new();
    let mut seen = 0;
    loop {
        let batch = client
            .run_query(DsRunQuery {
                project_id: PROJECT.to_string(),
                query_type: Some(run_query_request::QueryType::Query(Query {
                    kind: vec![KindExpression {
                        name: "Task".to_string(),
                    }],
                    limit: Some(1),
                    start_cursor: start_cursor.clone(),
                    ..Default::default()
                })),
                ..Default::default()
            })
            .await
            .expect("query")
            .into_inner()
            .batch
            .expect("batch");
        if batch.entity_results.is_empty() {
            break;
        }
        seen += batch.entity_results.len();
        start_cursor = batch.end_cursor;
    }

    assert_eq!(seen, 4);
    rig.assert_no_divergence().await;
    rig.shutdown().await;
}

#[tokio::test]
async fn http1_connections_are_relayed_to_the_primary() {
    let rig = Rig::start().await;

    let mut stream = tokio::net::TcpStream::connect(rig.proxy.addr)
        .await
        .expect("connect");
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .await
        .expect("send");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .await
        .expect("read response");

    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    rig.shutdown().await;
}

#[tokio::test]
async fn divergences_are_written_to_the_report_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("shadow.jsonl");

    let primary = spawn_local().await;
    let shadow_server = spawn_local().await;
    let mut config = ShadowConfig::new(
        "127.0.0.1:0".parse().expect("bind address"),
        primary.addr.to_string(),
        shadow_server.addr.to_string(),
    );
    config.report_path = Some(path.clone());
    let proxy = shadow::spawn(config).await.expect("proxy binds");

    // Only the primary has the document, so reading it diverges.
    firestore_at(primary.addr)
        .await
        .create_document(create("users", "alice", "Alice"))
        .await
        .expect("create on the primary directly");
    firestore_at(proxy.addr)
        .await
        .get_document(GetDocumentRequest {
            name: format!("{ROOT}/users/alice"),
            ..Default::default()
        })
        .await
        .expect("the primary has it");

    proxy.settled().await;
    let written = std::fs::read_to_string(&path).expect("report written");
    let line: serde_json::Value =
        serde_json::from_str(written.lines().next().expect("one line")).expect("JSON");
    assert_eq!(line["method"], "google.firestore.v1.Firestore/GetDocument");
    assert!(line["shadow"]
        .as_str()
        .expect("shadow")
        .starts_with("NotFound"));

    // The lines hold document contents, so only the owner may read them.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    proxy.shutdown().await.expect("proxy shuts down");
    primary.shutdown().await.expect("primary shuts down");
    shadow_server.shutdown().await.expect("shadow shuts down");
}

/// A Firestore backend that records the `authorization` of every call it gets.
async fn recording_firestore() -> (
    std::net::SocketAddr,
    std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) {
    use fireup::protos::google::firestore::v1::firestore_server::FirestoreServer;

    let config = local::LocalConfig::in_memory("127.0.0.1:0".parse().expect("bind address"));
    let store = local::build_store(&config).await.expect("in-memory store");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = seen.clone();
    let service = FirestoreServer::with_interceptor(
        local::firestore::FirestoreApi::new(store),
        move |request: tonic::Request<()>| {
            let authorization = request
                .metadata()
                .get("authorization")
                .map(|value| value.to_str().expect("ascii").to_string())
                .unwrap_or_default();
            record.lock().expect("lock").push(authorization);
            Ok(request)
        },
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("address");
    tokio::spawn(
        tonic::transport::Server::builder()
            .add_service(service)
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    (addr, seen)
}

#[cfg(unix)]
#[tokio::test]
async fn the_token_command_reaches_the_primary_and_never_the_shadow() {
    let (primary, primary_saw) = recording_firestore().await;
    let (shadow_addr, shadow_saw) = recording_firestore().await;

    let mut config = ShadowConfig::new(
        "127.0.0.1:0".parse().expect("bind address"),
        primary.to_string(),
        shadow_addr.to_string(),
    );
    config.primary_token_command = Some("echo real-token".to_string());
    let proxy = shadow::spawn(config).await.expect("proxy binds");

    let mut client = firestore_at(proxy.addr).await;
    let mut create_request = tonic::Request::new(create("users", "alice", "Alice"));
    create_request
        .metadata_mut()
        .insert("authorization", "Bearer owner".parse().expect("header"));
    client
        .create_document(create_request)
        .await
        .expect("create through the proxy");
    assert_eq!(
        query_names(&mut client, "users").await,
        [format!("{ROOT}/users/alice")],
        "a query without client credentials is still authorized on the primary"
    );

    proxy.settled().await;
    assert_eq!(
        *primary_saw.lock().expect("lock"),
        ["Bearer real-token", "Bearer real-token"]
    );
    assert_eq!(*shadow_saw.lock().expect("lock"), ["Bearer owner", ""]);
    assert_eq!(proxy.report.summary().diverged, 0);

    proxy.shutdown().await.expect("proxy shuts down");
}

#[cfg(unix)]
#[tokio::test]
async fn a_failing_token_command_fails_the_call_before_either_side_sees_it() {
    let (primary, primary_saw) = recording_firestore().await;
    let (shadow_addr, shadow_saw) = recording_firestore().await;

    let mut config = ShadowConfig::new(
        "127.0.0.1:0".parse().expect("bind address"),
        primary.to_string(),
        shadow_addr.to_string(),
    );
    config.primary_token_command = Some("exit 1".to_string());
    let proxy = shadow::spawn(config).await.expect("proxy binds");

    let status = firestore_at(proxy.addr)
        .await
        .create_document(create("users", "alice", "Alice"))
        .await
        .expect_err("no token, no call");
    assert_eq!(status.code(), Code::Unavailable);
    assert!(primary_saw.lock().expect("lock").is_empty());
    assert!(shadow_saw.lock().expect("lock").is_empty());

    proxy.shutdown().await.expect("proxy shuts down");
}

#[tokio::test]
async fn a_token_command_refuses_a_non_loopback_bind_unless_allowed() {
    let wildcard = |allow_non_loopback| {
        let mut config = ShadowConfig::new(
            "0.0.0.0:0".parse().expect("bind address"),
            "127.0.0.1:1",
            "127.0.0.1:1",
        );
        config.primary_token_command = Some("echo real-token".to_string());
        config.allow_non_loopback = allow_non_loopback;
        config
    };

    let error = shadow::spawn(wildcard(false))
        .await
        .err()
        .expect("a token on a wildcard bind is refused");
    assert!(
        error.to_string().contains("--allow-non-loopback"),
        "{error:#}"
    );

    let proxy = shadow::spawn(wildcard(true))
        .await
        .expect("the override binds");
    proxy.shutdown().await.expect("proxy shuts down");
}

#[tokio::test]
async fn a_slow_shadow_never_delays_the_client() {
    let primary = spawn_local().await;
    // A shadow that accepts connections and never says a word.
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let silent_addr = silent.local_addr().expect("addr");
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = silent.accept().await {
            held.push(stream);
        }
    });

    let mut config = ShadowConfig::new(
        "127.0.0.1:0".parse().expect("bind address"),
        primary.addr.to_string(),
        silent_addr.to_string(),
    );
    config.shadow_timeout = Duration::from_secs(3);
    let proxy = shadow::spawn(config).await.expect("proxy binds");

    // A client deadline well inside the shadow's timeout.
    let mut client = firestore_at(proxy.addr).await;
    for id in ["alice", "bob"] {
        let mut request = tonic::Request::new(create("users", id, id));
        request.set_timeout(Duration::from_millis(500));
        client
            .create_document(request)
            .await
            .expect("the primary's answer, without waiting for the shadow");
    }

    // The shadow's copy carries the client's deadline too, so either that or
    // the proxy's own timeout ends it; both count against the shadow.
    proxy.settled().await;
    let divergences = proxy.report.divergences();
    assert_eq!(divergences.len(), 2, "{divergences:#?}");
    for divergence in &divergences {
        assert!(
            ["Cancelled", "DeadlineExceeded"]
                .iter()
                .any(|code| divergence.shadow.starts_with(code)),
            "{:?}",
            divergence.shadow
        );
    }

    proxy.shutdown().await.expect("proxy shuts down");
    primary.shutdown().await.expect("primary shuts down");
}

#[tokio::test]
async fn messages_over_tonics_default_limit_pass_through() {
    let rig = Rig::start().await;
    let mut client = rig.firestore().await.max_decoding_message_size(usize::MAX);

    // Six documents of 900 KB each: every write is small, the listing is not.
    let filler = "x".repeat(900 * 1024);
    for n in 0..6 {
        client
            .create_document(create("big", &format!("d{n}"), &filler))
            .await
            .expect("create");
    }
    let listing = client
        .list_documents(ListDocumentsRequest {
            parent: ROOT.to_string(),
            collection_id: "big".to_string(),
            ..Default::default()
        })
        .await
        .expect("a listing over 4 MiB reaches the client")
        .into_inner();

    assert_eq!(listing.documents.len(), 6);
    rig.assert_no_divergence().await;
    rig.shutdown().await;
}

#[tokio::test]
async fn shutdown_stops_http1_relays() {
    let rig = Rig::start().await;

    // An unfinished request keeps the relay open, waiting on the primary.
    let mut stream = tokio::net::TcpStream::connect(rig.proxy.addr)
        .await
        .expect("connect");
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n")
        .await
        .expect("send");
    tokio::time::sleep(Duration::from_millis(200)).await;

    let Rig {
        primary,
        shadow,
        proxy,
    } = rig;
    proxy.shutdown().await.expect("proxy shuts down");

    let mut rest = Vec::new();
    let closed = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut rest))
        .await
        .expect("the relay is closed by shutdown");
    assert!(closed.is_ok_and(|read| read == 0), "{rest:?}");

    primary.shutdown().await.expect("primary shuts down");
    shadow.shutdown().await.expect("shadow shuts down");
}

/// Relay to `upstream`, holding back every chunk the client sends by `delay`:
/// a shadow that is correct but slow.
async fn delayed(upstream: std::net::SocketAddr, delay: Duration) -> std::net::SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let server = tokio::net::TcpStream::connect(upstream)
                .await
                .expect("connect upstream");
            let (mut client_read, mut client_write) = client.into_split();
            let (mut server_read, mut server_write) = server.into_split();
            tokio::spawn(async move {
                let mut buffer = vec![0; 64 * 1024];
                while let Ok(read @ 1..) = client_read.read(&mut buffer).await {
                    tokio::time::sleep(delay).await;
                    if server_write.write_all(&buffer[..read]).await.is_err() {
                        break;
                    }
                }
            });
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut server_read, &mut client_write).await;
            });
        }
    });
    addr
}

#[tokio::test]
async fn a_slow_shadow_still_gets_each_call_after_the_ones_it_depends_on() {
    let primary = spawn_local().await;
    let shadow_server = spawn_local().await;
    let proxy = shadow::spawn(ShadowConfig::new(
        "127.0.0.1:0".parse().expect("bind address"),
        primary.addr.to_string(),
        delayed(shadow_server.addr, Duration::from_millis(100))
            .await
            .to_string(),
    ))
    .await
    .expect("proxy binds");
    let mut client = firestore_at(proxy.addr).await;

    // The client sends the primary's transaction id back before the shadow has
    // even answered the begin. The shadow's copy has to wait for that answer
    // to know which id of its own to use.
    let transaction = client
        .begin_transaction(BeginTransactionRequest {
            database: DATABASE.to_string(),
            ..Default::default()
        })
        .await
        .expect("begin")
        .into_inner()
        .transaction;
    client
        .commit(CommitRequest {
            database: DATABASE.to_string(),
            transaction,
            writes: vec![Write {
                operation: Some(Operation::Update(Document {
                    name: format!("{ROOT}/users/bob"),
                    fields: HashMap::from([("name".to_string(), string_value("Bob"))]),
                    ..Default::default()
                })),
                ..Default::default()
            }],
            ..Default::default()
        })
        .await
        .expect("commit");
    // And reads what it wrote before the shadow has applied the write.
    client
        .get_document(GetDocumentRequest {
            name: format!("{ROOT}/users/bob"),
            ..Default::default()
        })
        .await
        .expect("get");

    proxy.settled().await;
    let divergences = proxy.report.divergences();
    assert!(divergences.is_empty(), "{divergences:#?}");
    assert_eq!(proxy.report.summary().matched, 3);

    proxy.shutdown().await.expect("proxy shuts down");
    primary.shutdown().await.expect("primary shuts down");
    shadow_server.shutdown().await.expect("shadow shuts down");
}

/// A Firestore write of `name: <text>` to `users/<id>`.
fn put(id: &str, text: &str) -> Write {
    Write {
        operation: Some(Operation::Update(Document {
            name: format!("{ROOT}/users/{id}"),
            fields: HashMap::from([("name".to_string(), string_value(text))]),
            ..Default::default()
        })),
        ..Default::default()
    }
}

async fn commit(client: &mut FirestoreClient<Channel>, writes: Vec<Write>) -> Vec<WriteResult> {
    client
        .commit(CommitRequest {
            database: DATABASE.to_string(),
            writes,
            ..Default::default()
        })
        .await
        .expect("commit")
        .into_inner()
        .write_results
}

#[tokio::test]
async fn an_update_time_precondition_from_the_primary_holds_on_the_shadow() {
    // Each side stamps the write from its own clock, 20 ms apart.
    let rig = Rig::start_with_shadow_delay(Duration::from_millis(20)).await;
    let mut client = rig.firestore().await;

    // A precondition copied from a commit's answer.
    let written = commit(&mut client, vec![put("carol", "Carol")]).await[0]
        .update_time
        .clone();
    let mut guarded = put("carol", "Carol 2");
    guarded.current_document = Some(Precondition {
        condition_type: written.map(precondition::ConditionType::UpdateTime),
    });
    commit(&mut client, vec![guarded]).await;

    // And one copied from a read.
    let read = client
        .get_document(GetDocumentRequest {
            name: format!("{ROOT}/users/carol"),
            ..Default::default()
        })
        .await
        .expect("get")
        .into_inner();
    client
        .update_document(UpdateDocumentRequest {
            document: Some(Document {
                name: read.name.clone(),
                fields: HashMap::from([("name".to_string(), string_value("Carol 3"))]),
                ..Default::default()
            }),
            current_document: Some(Precondition {
                condition_type: read
                    .update_time
                    .map(precondition::ConditionType::UpdateTime),
            }),
            ..Default::default()
        })
        .await
        .expect("update");

    rig.assert_no_divergence().await;
    rig.shutdown().await;
}

#[tokio::test]
async fn a_server_timestamp_reads_back_equal_on_both_sides() {
    let rig = Rig::start_with_shadow_delay(Duration::from_millis(20)).await;
    let mut client = rig.firestore().await;

    let mut stamped = put("dave", "Dave");
    stamped.update_transforms = vec![FieldTransform {
        field_path: "seen".to_string(),
        transform_type: Some(field_transform::TransformType::SetToServerValue(
            field_transform::ServerValue::RequestTime as i32,
        )),
    }];
    commit(&mut client, vec![stamped]).await;

    client
        .get_document(GetDocumentRequest {
            name: format!("{ROOT}/users/dave"),
            ..Default::default()
        })
        .await
        .expect("get");
    query_names(&mut client, "users").await;

    rig.assert_no_divergence().await;
    // The shadow really stored a time of its own: only the comparison is
    // spared it.
    let stored = |document: Document| document.fields["seen"].clone();
    let get = GetDocumentRequest {
        name: format!("{ROOT}/users/dave"),
        ..Default::default()
    };
    let primary = firestore_at(rig.primary.addr)
        .await
        .get_document(get.clone())
        .await
        .expect("get from the primary")
        .into_inner();
    let shadow = firestore_at(rig.shadow.addr)
        .await
        .get_document(get)
        .await
        .expect("get from the shadow")
        .into_inner();
    assert_ne!(stored(primary), stored(shadow));
    rig.shutdown().await;
}

#[tokio::test]
async fn a_server_time_is_restored_per_field_until_a_write_replaces_it() {
    let rig = Rig::start_with_shadow_delay(Duration::from_millis(20)).await;
    let mut client = rig.firestore().await;
    let get = GetDocumentRequest {
        name: format!("{ROOT}/users/fay"),
        ..Default::default()
    };

    // `fireup local` serves transforms of top-level fields only; unit tests
    // cover a server time inside a map.
    let mut stamped = put("fay", "Fay");
    stamped.update_transforms = vec![FieldTransform {
        field_path: "seen".to_string(),
        transform_type: Some(field_transform::TransformType::SetToServerValue(
            field_transform::ServerValue::RequestTime as i32,
        )),
    }];
    commit(&mut client, vec![stamped]).await;
    client.get_document(get.clone()).await.expect("get");
    rig.assert_no_divergence().await;

    // The client sets the field to the very time the shadow stamped. That is
    // an ordinary value now, stored equal on both sides, and no longer the
    // server's to swap.
    let shadow_seen = firestore_at(rig.shadow.addr)
        .await
        .get_document(get.clone())
        .await
        .expect("get from the shadow")
        .into_inner()
        .fields["seen"]
        .clone();
    let mut overwrite = put("fay", "Fay");
    if let Some(Operation::Update(document)) = &mut overwrite.operation {
        document.fields.insert("seen".to_string(), shadow_seen);
    }
    commit(&mut client, vec![overwrite]).await;
    client.get_document(get).await.expect("get");

    rig.assert_no_divergence().await;
    rig.shutdown().await;
}

#[tokio::test]
async fn a_document_created_without_an_id_gets_the_primarys_id_on_the_shadow() {
    let rig = Rig::start().await;
    let mut client = rig.firestore().await;

    let created = client
        .create_document(create("users", "", "Erin"))
        .await
        .expect("create")
        .into_inner();
    client
        .get_document(GetDocumentRequest {
            name: created.name.clone(),
            ..Default::default()
        })
        .await
        .expect("get");

    rig.assert_no_divergence().await;
    let mut shadow = firestore_at(rig.shadow.addr).await;
    assert_eq!(query_names(&mut shadow, "users").await, [created.name]);
    rig.shutdown().await;
}

#[tokio::test]
async fn datastore_follows_allocated_ids_versions_and_server_times() {
    let rig = Rig::start_with_shadow_delay(Duration::from_millis(20)).await;
    let mut client = rig.datastore().await;

    // An insert under an incomplete key, with a server-set timestamp.
    let incomplete = Key {
        partition_id: None,
        path: vec![PathElement {
            kind: "Task".to_string(),
            id_type: None,
        }],
    };
    let mut insert = upsert("unused");
    insert.operation = Some(mutation::Operation::Insert(Entity {
        key: Some(incomplete),
        ..Default::default()
    }));
    insert.property_transforms = vec![PropertyTransform {
        property: "touched".to_string(),
        transform_type: Some(property_transform::TransformType::SetToServerValue(
            property_transform::ServerValue::RequestTime as i32,
        )),
    }];
    let allocated = client
        .commit(DsCommit {
            project_id: PROJECT.to_string(),
            mode: commit_request::Mode::NonTransactional as i32,
            mutations: vec![insert],
            ..Default::default()
        })
        .await
        .expect("insert")
        .into_inner()
        .mutation_results[0]
        .key
        .clone()
        .expect("an allocated key");

    // Read it back by the primary's id, then write to it guarded by the
    // update time that read returned. (`fireup local` does not serve
    // `base_version`; versions are paired the same way.)
    let found = client
        .lookup(LookupRequest {
            project_id: PROJECT.to_string(),
            keys: vec![allocated.clone()],
            ..Default::default()
        })
        .await
        .expect("lookup")
        .into_inner()
        .found;
    assert_eq!(found.len(), 1, "the primary has the entity");
    let read_at = found[0].update_time.clone().expect("an update time");

    let mut guarded = upsert("unused");
    guarded.operation = Some(mutation::Operation::Update(Entity {
        key: Some(allocated),
        ..Default::default()
    }));
    guarded.conflict_detection_strategy =
        Some(mutation::ConflictDetectionStrategy::UpdateTime(read_at));
    client
        .commit(DsCommit {
            project_id: PROJECT.to_string(),
            mode: commit_request::Mode::NonTransactional as i32,
            mutations: vec![guarded],
            ..Default::default()
        })
        .await
        .expect("guarded update");

    rig.assert_no_divergence().await;
    rig.shutdown().await;
}
