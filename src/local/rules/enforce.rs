//! Deciding a Firestore request against a project's rules.
//!
//! A [`Gate`] is built once per request, for the database the request
//! addresses, and every document the request reads or writes is passed
//! through it:
//!
//! * a project with **no rules loaded** is open — the gate lets everything
//!   through, as before rules existed;
//! * a **`Bearer owner`** caller bypasses rules, the way a server client
//!   library does, but only when it connects from a loopback address. The
//!   credential is a constant anyone can send, so honouring it from another
//!   host would let that host skip every rule;
//! * everyone else is checked: a document is allowed only when some `allow`
//!   statement for its path and method evaluates to `true`, and denied —
//!   `PERMISSION_DENIED` — otherwise, including when nothing matches.
//!
//! A denial is decided before the store is written, and before a denied
//! document is returned. A write's rules see the document as it is and as it
//! will be — [`store::mutate`] computes `request.resource` exactly as the
//! commit will — and each checked write adds a guard to the commit that aborts
//! it if the document changed between the check and the write, so a decision
//! cannot be made against a state the write no longer lands on.
//!
//! Queries are checked document by document with `list`, and a query is
//! refused whole when any document it returns is denied. The public docs say
//! rules are not filters; a query the rules would not allow everywhere should
//! fail, not quietly come back shorter.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::Arc;

use prost_types::Timestamp;
use serde_json::Value as Json;
use tonic::metadata::MetadataMap;
use tonic::{Request, Status};
use tracing::debug;

use super::eval::{self, Documents, Failure, Lookup, Scope, Value};
use super::method::{write_method, Method, WriteKind};
use super::path::{document_path, Binding};
use super::request_auth::{CredentialError, RequestAuth};
use super::{RulesEngine, Ruleset};
use crate::local::names::parse_document_name;
use crate::local::store::{self, Mutation, PendingWrite, Precondition, SharedStore};
use crate::protos::google::firestore::v1::{value::ValueType, Document, Value as FirestoreValue};

/// How many documents `get()` and `exists()` may read for a request that
/// touches one document, and for one that touches several — the documented
/// limits.
pub const SINGLE_DOCUMENT_LOOKUPS: usize = 10;
pub const MULTI_DOCUMENT_LOOKUPS: usize = 20;

/// The start of every denial, as the public docs and client SDKs word it.
const DENIED: &str = "Missing or insufficient permissions.";

/// Who sent a request: what it carries and where it came from. Taken before
/// the request is unwrapped.
#[derive(Debug, Clone)]
pub struct Caller {
    metadata: MetadataMap,
    peer: Option<SocketAddr>,
}

impl Caller {
    pub fn of<T>(request: &Request<T>) -> Self {
        Self {
            metadata: request.metadata().clone(),
            peer: request.remote_addr(),
        }
    }

    /// A caller from parts, for tests and anything not served over tonic.
    pub fn new(metadata: MetadataMap, peer: Option<SocketAddr>) -> Self {
        Self { metadata, peer }
    }

    /// Whether the connection came from this host. An unknown peer is not.
    fn is_loopback(&self) -> bool {
        self.peer
            .is_some_and(|peer| peer.ip().to_canonical().is_loopback())
    }
}

/// The documents `get()` has read for one request, and how many more it may.
pub struct Lookups {
    found: HashMap<Vec<String>, Option<Value>>,
    limit: usize,
}

impl Lookups {
    pub fn new(limit: usize) -> Self {
        Self {
            found: HashMap::new(),
            limit,
        }
    }

    /// Lookups for a request touching `documents` documents.
    pub fn for_documents(documents: usize) -> Self {
        Self::new(if documents > 1 {
            MULTI_DOCUMENT_LOOKUPS
        } else {
            SINGLE_DOCUMENT_LOOKUPS
        })
    }
}

impl Documents for Lookups {
    fn lookup(&self, path: &[String]) -> Lookup {
        match self.found.get(path) {
            Some(Some(resource)) => Lookup::Found(resource.clone()),
            Some(None) => Lookup::Missing,
            None if self.found.len() >= self.limit => Lookup::Refused(format!(
                "more than {} documents read by get() and exists() for one request",
                self.limit
            )),
            None => Lookup::Unknown,
        }
    }
}

/// The writes of one request checked so far: what each document will look
/// like after them, and the guards that pin what they were checked against.
#[derive(Default)]
pub struct Writes {
    after: HashMap<String, Option<Document>>,
    guards: Vec<PendingWrite>,
}

impl Writes {
    /// One `Verify` per document a write was checked against, to commit ahead
    /// of the writes. Empty when nothing was checked.
    pub fn into_guards(self) -> Vec<PendingWrite> {
        self.guards
    }
}

/// How one request is checked.
#[derive(Clone)]
pub struct Gate {
    /// `projects/{p}/databases/{d}/documents`: the only root the request may
    /// touch.
    root: String,
    kind: GateKind,
}

#[derive(Clone)]
enum GateKind {
    /// No rules loaded for the project.
    Open,
    /// A local server client (`Bearer owner` from loopback).
    Bypass,
    Checked(Arc<Checked>),
}

struct Checked {
    ruleset: Arc<Ruleset>,
    store: SharedStore,
    project: String,
    database: String,
    /// `request.auth`.
    auth: Value,
}

impl Gate {
    /// The gate for a request from `caller` to the database whose documents
    /// root is `root`, read from the request's own resource name — never from
    /// the server's configured project, so a token minted for one project is
    /// not accepted for another.
    pub fn new(
        rules: &RulesEngine,
        store: &SharedStore,
        caller: &Caller,
        root: &str,
    ) -> Result<Self, Status> {
        let (project, database) = split_root(root)?;
        let open = Self {
            root: root.to_string(),
            kind: GateKind::Open,
        };
        let Some(ruleset) = rules.ruleset(project) else {
            rules.note_open(project);
            return Ok(open);
        };

        let auth =
            RequestAuth::from_metadata(&caller.metadata, project).map_err(unauthenticated)?;
        let auth = match auth {
            RequestAuth::Privileged if caller.is_loopback() => {
                return Ok(Self {
                    kind: GateKind::Bypass,
                    ..open
                })
            }
            RequestAuth::Privileged => {
                return Err(Status::unauthenticated(
                    "`Bearer owner` is accepted only from a loopback address; this connection \
                     came from another host",
                ))
            }
            RequestAuth::Unauthenticated => Value::Null,
            RequestAuth::User(user) => Value::map(BTreeMap::from([
                ("uid".to_string(), Value::String(user.uid)),
                ("token".to_string(), json_value(&Json::Object(user.token))),
            ])),
        };
        Ok(Self {
            kind: GateKind::Checked(Arc::new(Checked {
                ruleset,
                store: store.clone(),
                project: project.to_string(),
                database: database.to_string(),
                auth,
            })),
            ..open
        })
    }

    /// Whether requests through this gate are checked against rules.
    pub fn checks(&self) -> bool {
        matches!(self.kind, GateKind::Checked(_))
    }

    /// Refuse a request this gate cannot check at all: one that reads or
    /// writes no single document, such as `ListCollectionIds`, which no
    /// public source maps to a rule method. Open and bypassing gates let it
    /// through.
    pub fn unmapped(&self, rpc: &str) -> Result<(), Status> {
        if !self.checks() {
            return Ok(());
        }
        Err(Status::permission_denied(format!(
            "{DENIED} ({rpc} has no rule method; it is served to server client libraries only)"
        )))
    }

    /// Check reading `name` with `method`; `document` is what is stored there.
    pub async fn read(
        &self,
        lookups: &mut Lookups,
        method: Method,
        name: &str,
        document: Option<&Document>,
        now: &Timestamp,
    ) -> Result<(), Status> {
        let segments = self.segments(name)?;
        let GateKind::Checked(checked) = &self.kind else {
            return Ok(());
        };
        checked
            .decide(lookups, method, &segments, document, None, now)
            .await
    }

    /// Check one write of a request, before anything is committed.
    ///
    /// `now` must be the commit time the write will be applied with, so that
    /// `request.resource` holds what a `serverTimestamp` will resolve to and
    /// `request.time` equals it.
    pub async fn write(
        &self,
        lookups: &mut Lookups,
        writes: &mut Writes,
        write: &PendingWrite,
        now: &Timestamp,
    ) -> Result<(), Status> {
        let name = write.mutation.name().to_string();
        let segments = self.segments(&name)?;
        let GateKind::Checked(checked) = &self.kind else {
            return Ok(());
        };

        let stored = match writes.after.get(&name) {
            Some(document) => document.clone(),
            None => {
                let stored = checked.store.get(&name).await?;
                writes.guards.push(guard(&name, stored.as_ref()));
                stored
            }
        };
        let kind = match write.mutation {
            Mutation::Delete { .. } => WriteKind::Delete,
            Mutation::Verify { .. } => return Ok(()),
            Mutation::Put(_) | Mutation::Merge { .. } => WriteKind::Set,
        };
        let method = write_method(kind, stored.is_some());
        let (after, _) = store::mutate(write.clone(), stored.clone(), now);

        checked
            .decide(
                lookups,
                method,
                &segments,
                stored.as_ref(),
                after.as_ref().filter(|_| method != Method::Delete),
                now,
            )
            .await?;
        writes.after.insert(name, after);
        Ok(())
    }

    /// The document path after `documents/`, refusing a document outside
    /// this gate's database: it would be checked against the wrong rules.
    fn segments(&self, name: &str) -> Result<Vec<String>, Status> {
        let parsed = parse_document_name(name)?;
        if parsed.root != self.root {
            return Err(Status::invalid_argument(format!(
                "{name} is not in {}; one request addresses one database",
                self.root
            )));
        }
        Ok(parsed.segments)
    }
}

impl Checked {
    /// Decide, fetching each document `get()` asks for and deciding again,
    /// until the answer no longer depends on an unread document.
    async fn decide(
        &self,
        lookups: &mut Lookups,
        method: Method,
        segments: &[String],
        resource: Option<&Document>,
        request_resource: Option<&Document>,
        now: &Timestamp,
    ) -> Result<(), Status> {
        loop {
            let decision =
                self.decide_once(lookups, method, segments, resource, request_resource, now);
            match decision {
                Ok(()) => return Ok(()),
                Err(Failure::Need(path)) => {
                    let name = format!("projects/{}/{}", self.project, path.join("/"));
                    let document = self.store.get(&name).await?;
                    let value = document.map(|document| self.resource(&path[3..], &document));
                    lookups.found.insert(path, value);
                }
                Err(Failure::Error(reason)) => {
                    let path = format!("/{}", document_path(&self.database, segments).join("/"));
                    debug!(%method, %path, %reason, "denied by security rules");
                    return Err(Status::permission_denied(format!(
                        "{DENIED} ({method} on {path}: {reason})"
                    )));
                }
            }
        }
    }

    /// One evaluation of every applicable `allow`. `Ok` allows; `Need` asks
    /// for a document; `Error` denies, saying why.
    fn decide_once(
        &self,
        lookups: &Lookups,
        method: Method,
        segments: &[String],
        resource: Option<&Document>,
        request_resource: Option<&Document>,
        now: &Timestamp,
    ) -> Result<(), Failure> {
        let applicable = self.ruleset.applicable(&self.database, segments, method);
        if applicable.is_empty() {
            return Err(Failure::Error(format!(
                "no allow statement for {method} matches this path"
            )));
        }

        let path = document_path(&self.database, segments);
        let request = BTreeMap::from([
            ("auth".to_string(), self.auth.clone()),
            (
                "method".to_string(),
                Value::String(method.name().to_string()),
            ),
            ("path".to_string(), Value::path(path)),
            ("time".to_string(), Value::Timestamp(request_time(now))),
            (
                "resource".to_string(),
                request_resource.map_or(Value::Null, |document| self.resource(segments, document)),
            ),
        ]);
        let globals = BTreeMap::from([
            ("request".to_string(), Value::map(request)),
            (
                "resource".to_string(),
                resource.map_or(Value::Null, |document| self.resource(segments, document)),
            ),
        ]);

        let mut reason = String::new();
        for found in &applicable {
            let Some(condition) = &found.allow.condition else {
                return Ok(());
            };
            let bindings: BTreeMap<String, Value> = found
                .bindings
                .iter()
                .map(|(name, binding)| {
                    let value = match binding {
                        Binding::Segment(segment) => Value::String(segment.clone()),
                        Binding::Path(segments) => Value::path(segments.clone()),
                    };
                    (name.clone(), value)
                })
                .collect();
            let scope = Scope {
                globals: &globals,
                bindings: &bindings,
                functions: &found.functions,
                service_functions: &self.ruleset.rules().functions,
                database: &self.database,
                documents: lookups,
            };
            let line = condition.line;
            match eval::evaluate(&condition.expr, &scope) {
                Ok(Value::Bool(true)) => return Ok(()),
                Ok(Value::Bool(false)) => {
                    reason = format!("the condition on line {line} is false");
                }
                Ok(other) => {
                    reason = format!(
                        "the condition on line {line} is a {}, not a bool",
                        other.type_name()
                    );
                }
                Err(Failure::Error(message)) => {
                    reason = format!("the condition on line {line} failed: {message}");
                }
                Err(need) => return Err(need),
            }
        }
        Err(Failure::Error(reason))
    }

    /// A document as `resource` and `get()` show it.
    fn resource(&self, segments: &[String], document: &Document) -> Value {
        let fields = document
            .fields
            .iter()
            .map(|(name, value)| (name.clone(), firestore_value(value)))
            .collect();
        Value::map(BTreeMap::from([
            ("data".to_string(), Value::map(fields)),
            (
                "id".to_string(),
                Value::String(segments.last().cloned().unwrap_or_default()),
            ),
            (
                "__name__".to_string(),
                Value::path(document_path(&self.database, segments)),
            ),
        ]))
    }
}

/// The guard pinning a document at the state a write was checked against.
fn guard(name: &str, stored: Option<&Document>) -> PendingWrite {
    let precondition = match stored {
        None => Precondition::Exists(false),
        Some(document) => match &document.update_time {
            Some(update_time) => Precondition::UpdateTime(update_time.clone()),
            None => Precondition::Exists(true),
        },
    };
    PendingWrite::guarded(
        Mutation::Verify {
            name: name.to_string(),
        },
        Some(precondition),
    )
}

/// `request.time`: the commit time at the millisecond precision a
/// `serverTimestamp` resolves to, so that
/// `request.resource.data.createdAt == request.time` holds for one.
fn request_time(now: &Timestamp) -> Timestamp {
    Timestamp {
        seconds: now.seconds,
        nanos: now.nanos / 1_000_000 * 1_000_000,
    }
}

/// `projects/{p}/databases/{d}/documents` → `(p, d)`.
fn split_root(root: &str) -> Result<(&str, &str), Status> {
    match root.split('/').collect::<Vec<_>>()[..] {
        ["projects", project, "databases", database, "documents"]
            if !project.is_empty() && !database.is_empty() =>
        {
            Ok((project, database))
        }
        _ => Err(Status::invalid_argument(format!(
            "{root:?} is not a database documents root"
        ))),
    }
}

fn unauthenticated(error: CredentialError) -> Status {
    Status::unauthenticated(error.message())
}

/// A stored Firestore value as a rules value.
pub fn firestore_value(value: &FirestoreValue) -> Value {
    match &value.value_type {
        None | Some(ValueType::NullValue(_)) => Value::Null,
        Some(ValueType::BooleanValue(value)) => Value::Bool(*value),
        Some(ValueType::IntegerValue(value)) => Value::Int(*value),
        Some(ValueType::DoubleValue(value)) => Value::Float(*value),
        Some(ValueType::TimestampValue(value)) => Value::Timestamp(value.clone()),
        Some(ValueType::StringValue(value)) => Value::String(value.clone()),
        Some(ValueType::BytesValue(value)) => Value::Bytes(Arc::new(value.clone())),
        Some(ValueType::ReferenceValue(name)) => Value::path(
            // `projects/{p}/databases/...` → `databases/...`, the shape every
            // other path in rules has.
            name.split('/').skip(2).map(str::to_string).collect(),
        ),
        Some(ValueType::GeoPointValue(point)) => Value::LatLng(point.latitude, point.longitude),
        Some(ValueType::ArrayValue(array)) => {
            Value::list(array.values.iter().map(firestore_value).collect())
        }
        Some(ValueType::MapValue(map)) => Value::map(
            map.fields
                .iter()
                .map(|(key, value)| (key.clone(), firestore_value(value)))
                .collect(),
        ),
        // Pipeline expressions, never stored in a document.
        Some(
            ValueType::FieldReferenceValue(_)
            | ValueType::VariableReferenceValue(_)
            | ValueType::FunctionValue(_)
            | ValueType::PipelineValue(_),
        ) => Value::Null,
    }
}

/// A token claim as a rules value.
fn json_value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(number) => match number.as_i64() {
            Some(int) => Value::Int(int),
            None => Value::Float(number.as_f64().unwrap_or(f64::NAN)),
        },
        Json::String(text) => Value::String(text.clone()),
        Json::Array(items) => Value::list(items.iter().map(json_value).collect()),
        Json::Object(entries) => Value::map(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), json_value(value)))
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::store::MemoryStore;

    const ROOT: &str = "projects/demo/databases/(default)/documents";

    fn engine(body: &str) -> RulesEngine {
        let engine = RulesEngine::new();
        let source = format!(
            "rules_version = '2';\nservice cloud.firestore {{\n  \
             match /databases/{{database}}/documents {{\n{body}\n  }}\n}}\n"
        );
        engine.load("demo", Ruleset::from_source(source).expect("ruleset"));
        engine
    }

    fn store() -> SharedStore {
        Arc::new(MemoryStore::new())
    }

    fn caller(authorization: Option<&str>, peer: Option<&str>) -> Caller {
        let mut metadata = MetadataMap::new();
        if let Some(value) = authorization {
            metadata.insert("authorization", value.parse().expect("ascii"));
        }
        Caller::new(
            metadata,
            peer.map(|peer| peer.parse().expect("socket address")),
        )
    }

    fn put(path: &str) -> PendingWrite {
        PendingWrite::new(Mutation::Put(Document {
            name: format!("{ROOT}/{path}"),
            ..Default::default()
        }))
    }

    #[test]
    fn bearer_owner_is_honoured_only_from_loopback() {
        let rules = engine("    match /{document=**} { allow read: if false; }");
        let store = store();
        for peer in ["127.0.0.1:9", "[::1]:9", "[::ffff:127.0.0.1]:9"] {
            let gate = Gate::new(
                &rules,
                &store,
                &caller(Some("Bearer owner"), Some(peer)),
                ROOT,
            )
            .unwrap_or_else(|status| panic!("{peer}: {status:?}"));
            assert!(!gate.checks(), "{peer} is loopback, so owner bypasses");
        }
        for peer in [Some("10.0.0.5:9"), Some("[2001:db8::1]:9"), None] {
            let refused = Gate::new(&rules, &store, &caller(Some("Bearer owner"), peer), ROOT)
                .err()
                .unwrap_or_else(|| panic!("{peer:?} must not bypass rules"));
            assert_eq!(refused.code(), tonic::Code::Unauthenticated, "{peer:?}");
        }
    }

    #[test]
    fn a_project_without_rules_is_open_and_needs_no_credential() {
        let rules = engine("    match /{document=**} { allow read: if false; }");
        let gate = Gate::new(
            &rules,
            &store(),
            &caller(Some("Basic nonsense"), None),
            "projects/other/databases/(default)/documents",
        )
        .expect("an open project reads no credential");
        assert!(!gate.checks());
        assert!(gate.unmapped("ListCollectionIds").is_ok());
    }

    #[tokio::test]
    async fn a_document_of_another_database_is_refused_even_when_open() {
        let rules = RulesEngine::new();
        let gate = Gate::new(&rules, &store(), &caller(None, None), ROOT).expect("open");
        let elsewhere = "projects/locked/databases/(default)/documents/a/b";
        let refused = gate
            .read(
                &mut Lookups::new(1),
                Method::Get,
                elsewhere,
                None,
                &Timestamp::default(),
            )
            .await
            .expect_err("checking it against this project's rules would be a bypass");
        assert_eq!(refused.code(), tonic::Code::InvalidArgument);
    }

    #[tokio::test]
    async fn a_write_is_pinned_to_the_state_it_was_checked_against() {
        let rules = engine("    match /notes/{note} { allow create: if true; }");
        let store = store();
        let gate =
            Gate::new(&rules, &store, &caller(None, Some("127.0.0.1:9")), ROOT).expect("gate");
        let now = crate::local::store::now_timestamp();
        let mut writes = Writes::default();
        gate.write(&mut Lookups::new(1), &mut writes, &put("notes/a"), &now)
            .await
            .expect("a create is allowed");
        let guards = writes.into_guards();
        assert_eq!(guards.len(), 1);

        // Someone else creates the document between the check and the
        // commit, so the write would now be an update the rules never saw.
        store
            .commit(vec![put("notes/a")], now.clone())
            .await
            .expect("the racing write");
        let mut batch = guards;
        batch.push(put("notes/a"));
        let status: Status = store
            .commit(batch, now)
            .await
            .expect_err("the guard notices")
            .into();
        assert_eq!(status.code(), tonic::Code::Aborted, "{status:?}");
    }

    #[tokio::test]
    async fn get_reads_stop_at_the_lookup_limit() {
        let rules = engine(
            "    match /notes/{note} { allow get: if \
             !exists(/databases/$(database)/documents/a/1) \
             && !exists(/databases/$(database)/documents/a/2) \
             && !exists(/databases/$(database)/documents/a/3); }",
        );
        let gate = Gate::new(&rules, &store(), &caller(None, None), ROOT).expect("gate");
        let name = format!("{ROOT}/notes/x");
        let now = Timestamp::default();
        gate.read(&mut Lookups::new(3), Method::Get, &name, None, &now)
            .await
            .expect("three lookups fit a limit of three");
        let denied = gate
            .read(&mut Lookups::new(2), Method::Get, &name, None, &now)
            .await
            .expect_err("the third lookup is over a limit of two");
        assert_eq!(denied.code(), tonic::Code::PermissionDenied);
        assert!(
            denied.message().contains("more than 2 documents"),
            "{denied:?}"
        );
    }

    #[tokio::test]
    async fn a_denial_says_which_condition_and_why() {
        let rules = engine(
            "    match /users/{userId} {\n      allow get: if request.auth.uid == userId;\n    }",
        );
        let gate = Gate::new(&rules, &store(), &caller(None, None), ROOT).expect("gate");
        let denied = gate
            .read(
                &mut Lookups::new(1),
                Method::Get,
                &format!("{ROOT}/users/alice"),
                None,
                &Timestamp::default(),
            )
            .await
            .expect_err("signed out");
        assert_eq!(
            denied.message(),
            "Missing or insufficient permissions. (get on \
             /databases/(default)/documents/users/alice: the condition on line 5 failed: \
             `.uid` of null)"
        );
        let unmatched = gate
            .read(
                &mut Lookups::new(1),
                Method::List,
                &format!("{ROOT}/users/alice"),
                None,
                &Timestamp::default(),
            )
            .await
            .expect_err("no list rule");
        assert!(unmatched.message().contains("no allow statement for list"));
        assert!(gate.unmapped("ListCollectionIds").is_err());
    }

    #[test]
    fn stored_values_reach_rules_with_their_types() {
        use crate::protos::google::firestore::v1::{ArrayValue, MapValue};
        use crate::protos::google::r#type::LatLng;

        let value = |value_type| FirestoreValue {
            value_type: Some(value_type),
        };
        let reference = firestore_value(&value(ValueType::ReferenceValue(format!(
            "{ROOT}/users/alice"
        ))));
        assert!(eval::equal(
            &reference,
            &Value::path(
                ["databases", "(default)", "documents", "users", "alice"]
                    .map(String::from)
                    .to_vec()
            )
        ));
        let point = firestore_value(&value(ValueType::GeoPointValue(LatLng {
            latitude: 1.0,
            longitude: 2.0,
        })));
        assert!(matches!(point, Value::LatLng(lat, lng) if lat == 1.0 && lng == 2.0));
        let nested = firestore_value(&value(ValueType::MapValue(MapValue {
            fields: [(
                "list".to_string(),
                value(ValueType::ArrayValue(ArrayValue {
                    values: vec![
                        value(ValueType::IntegerValue(1)),
                        value(ValueType::NullValue(0)),
                    ],
                })),
            )]
            .into(),
        })));
        let Value::Map(entries) = nested else {
            panic!("a map");
        };
        assert!(matches!(&entries["list"], Value::List(items) if items.len() == 2));
        assert!(matches!(
            json_value(&serde_json::json!({ "n": 1.5, "i": 2, "s": "x" })),
            Value::Map(claims) if matches!(claims["n"], Value::Float(_)) && matches!(claims["i"], Value::Int(2))
        ));
    }
}
