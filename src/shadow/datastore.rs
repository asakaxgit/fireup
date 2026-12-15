//! The `google.datastore.v1.Datastore` side of the shadow proxy.

use std::collections::HashMap;
use std::sync::Arc;

use prost_types::Timestamp;
use tonic::transport::Channel;
use tonic::{Request, Response, Status};

use super::{as_is, nothing_to_learn, present, Mirror, MAX_MESSAGE_SIZE};
use crate::protos::google::datastore::v1::datastore_client::DatastoreClient;
use crate::protos::google::datastore::v1::datastore_server::Datastore;
use crate::protos::google::datastore::v1::value::ValueType;
use crate::protos::google::datastore::v1::{
    aggregation_query, commit_request, key::path_element::IdType, mutation, read_options,
    run_aggregation_query_request, run_query_request, transaction_options, AggregationResult,
    AllocateIdsRequest, AllocateIdsResponse, BeginTransactionRequest, BeginTransactionResponse,
    CommitRequest, CommitResponse, Entity, EntityResult, Key, LookupRequest, LookupResponse,
    Mutation, MutationResult, Query, QueryResultBatch, ReadOptions, ReserveIdsRequest,
    ReserveIdsResponse, RollbackRequest, RollbackResponse, RunAggregationQueryRequest,
    RunAggregationQueryResponse, RunQueryRequest, RunQueryResponse, TransactionOptions, Value,
};

/// Fully qualified name of a Datastore RPC, as it appears in the report.
macro_rules! rpc {
    ($name:literal) => {
        concat!("google.datastore.v1.Datastore/", $name)
    };
}

/// Proxies Datastore calls to the primary and mirrors them to the shadow.
pub struct DatastoreShadow {
    mirror: Arc<Mirror>,
}

impl DatastoreShadow {
    pub(crate) fn new(mirror: Arc<Mirror>) -> Self {
        Self { mirror }
    }

    fn primary(&self) -> DatastoreClient<Channel> {
        client(self.mirror.primary.clone())
    }

    fn shadow(&self) -> DatastoreClient<Channel> {
        client(self.mirror.shadow.clone())
    }
}

fn client(channel: Channel) -> DatastoreClient<Channel> {
    DatastoreClient::new(channel)
        .max_decoding_message_size(MAX_MESSAGE_SIZE)
        .max_encoding_message_size(MAX_MESSAGE_SIZE)
}

// ---------------------------------------------------------------------------
// Rewriting the shadow's copy of a request.

fn rewrite_options(mirror: &Mirror, options: &mut TransactionOptions) {
    if let Some(transaction_options::Mode::ReadWrite(read_write)) = &mut options.mode {
        mirror
            .transactions
            .translate(&mut read_write.previous_transaction);
    }
}

fn rewrite_read_options(mirror: &Mirror, options: &mut Option<ReadOptions>) {
    use read_options::ConsistencyType;
    match options.as_mut().and_then(|o| o.consistency_type.as_mut()) {
        Some(ConsistencyType::Transaction(id)) => mirror.transactions.translate(id),
        Some(ConsistencyType::NewTransaction(options)) => rewrite_options(mirror, options),
        _ => {}
    }
}

fn rewrite_cursors(mirror: &Mirror, query: &mut Query) {
    mirror.cursors.translate(&mut query.start_cursor);
    mirror.cursors.translate(&mut query.end_cursor);
}

fn rewrite_lookup(mirror: &Mirror, request: &mut LookupRequest) {
    rewrite_read_options(mirror, &mut request.read_options);
}

fn rewrite_query(mirror: &Mirror, request: &mut RunQueryRequest) {
    rewrite_read_options(mirror, &mut request.read_options);
    if let Some(run_query_request::QueryType::Query(query)) = &mut request.query_type {
        rewrite_cursors(mirror, query);
    }
}

fn rewrite_aggregation(mirror: &Mirror, request: &mut RunAggregationQueryRequest) {
    rewrite_read_options(mirror, &mut request.read_options);
    if let Some(run_aggregation_query_request::QueryType::AggregationQuery(aggregation)) =
        &mut request.query_type
    {
        if let Some(aggregation_query::QueryType::NestedQuery(query)) = &mut aggregation.query_type
        {
            rewrite_cursors(mirror, query);
        }
    }
}

fn rewrite_begin(mirror: &Mirror, request: &mut BeginTransactionRequest) {
    if let Some(options) = &mut request.transaction_options {
        rewrite_options(mirror, options);
    }
}

fn rewrite_commit(mirror: &Mirror, request: &mut CommitRequest) {
    use commit_request::TransactionSelector;
    let (project, database) = (request.project_id.clone(), request.database_id.clone());
    match &mut request.transaction_selector {
        Some(TransactionSelector::Transaction(id)) => mirror.transactions.translate(id),
        Some(TransactionSelector::SingleUseTransaction(options)) => {
            rewrite_options(mirror, options)
        }
        None => {}
    }
    request
        .mutations
        .iter_mut()
        .for_each(|mutation| rewrite_conflict_detection(mirror, &project, &database, mutation));
}

/// A base version or update time the client copied from a primary answer,
/// swapped for the shadow's own for that entity.
fn rewrite_conflict_detection(
    mirror: &Mirror,
    project: &str,
    database: &str,
    mutation: &mut Mutation,
) {
    use mutation::ConflictDetectionStrategy;
    let Some(scope) = mutated_key(mutation).map(|key| entity_scope(key, project, database)) else {
        return;
    };
    match &mut mutation.conflict_detection_strategy {
        Some(ConflictDetectionStrategy::BaseVersion(version)) => {
            mirror.update_times.translate_version(&scope, version)
        }
        Some(ConflictDetectionStrategy::UpdateTime(time)) => {
            mirror.update_times.translate_time(&scope, time)
        }
        None => {}
    }
}

/// An entity written under an incomplete key gets the id the primary allocated
/// on the shadow too, so later calls naming it reach the same entity on both
/// sides. The primary returns a key only for the mutations that allocated one.
fn follow_commit(request: &mut CommitRequest, primary: Result<&CommitResponse, &Status>) {
    let Ok(primary) = primary else {
        return;
    };
    for (mutation, result) in request.mutations.iter_mut().zip(&primary.mutation_results) {
        let allocated = result
            .key
            .as_ref()
            .and_then(|key| key.path.last())
            .and_then(|leaf| leaf.id_type.clone());
        let leaf = match &mut mutation.operation {
            Some(mutation::Operation::Insert(entity) | mutation::Operation::Upsert(entity)) => {
                entity.key.as_mut().and_then(|key| key.path.last_mut())
            }
            _ => None,
        };
        if let (Some(leaf), Some(allocated)) = (leaf, allocated) {
            if leaf.id_type.is_none() {
                leaf.id_type = Some(allocated);
            }
        }
    }
}

/// The key a mutation writes, as the client sent it.
fn mutated_key(mutation: &Mutation) -> Option<&Key> {
    use mutation::Operation;
    match mutation.operation.as_ref()? {
        Operation::Insert(entity) | Operation::Update(entity) | Operation::Upsert(entity) => {
            entity.key.as_ref()
        }
        Operation::Delete(key) => Some(key),
    }
}

/// What a stamp is paired under: the entity's project, database, namespace and
/// path. A client may leave a key's project and database unset in a request
/// while the answer fills them in, so an unset one is the request's.
fn entity_scope(key: &Key, project: &str, database: &str) -> String {
    let partition = key.partition_id.clone().unwrap_or_default();
    let or_request = |set: String, request: &str| {
        if set.is_empty() {
            request.to_string()
        } else {
            set
        }
    };
    let project = or_request(partition.project_id, project);
    let database = or_request(partition.database_id, database);
    format!(
        "{:?}",
        (project, database, partition.namespace_id, &key.path)
    )
}

/// A property path's names, outermost first: dots separate them, and a
/// backslash makes the character after it part of the name.
fn property_path(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut name = String::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        match character {
            '.' => names.push(std::mem::take(&mut name)),
            '\\' => name.extend(characters.next()),
            character => name.push(character),
        }
    }
    names.push(name);
    names
}

fn rewrite_rollback(mirror: &Mirror, request: &mut RollbackRequest) {
    mirror.transactions.translate(&mut request.transaction);
}

// ---------------------------------------------------------------------------
// Learning.

fn learn_lookup(
    mirror: &Mirror,
    request: &LookupRequest,
    primary: Result<&LookupResponse, &Status>,
    shadow: Result<&LookupResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror
            .transactions
            .learn(&primary.transaction, &shadow.transaction);
        let request = (request.project_id.as_str(), request.database_id.as_str());
        learn_update_times(mirror, request, &primary.found, &shadow.found);
    }
}

fn learn_query(
    mirror: &Mirror,
    request: &RunQueryRequest,
    primary: Result<&RunQueryResponse, &Status>,
    shadow: Result<&RunQueryResponse, &Status>,
) {
    let (Ok(primary), Ok(shadow)) = (primary, shadow) else {
        return;
    };
    mirror
        .transactions
        .learn(&primary.transaction, &shadow.transaction);

    // Any of these can come back as a `start_cursor` or `end_cursor`. Results
    // pair up by position; past the shorter batch there is nothing to pair,
    // and the comparison already reports the length difference.
    if let (Some(primary), Some(shadow)) = (&primary.batch, &shadow.batch) {
        mirror
            .cursors
            .learn(&primary.end_cursor, &shadow.end_cursor);
        mirror
            .cursors
            .learn(&primary.skipped_cursor, &shadow.skipped_cursor);
        for (primary, shadow) in primary.entity_results.iter().zip(&shadow.entity_results) {
            mirror.cursors.learn(&primary.cursor, &shadow.cursor);
        }
        let request = (request.project_id.as_str(), request.database_id.as_str());
        let (primary, shadow) = (&primary.entity_results, &shadow.entity_results);
        learn_update_times(mirror, request, primary, shadow);
    }
}

fn learn_aggregation(
    mirror: &Mirror,
    _: &RunAggregationQueryRequest,
    primary: Result<&RunAggregationQueryResponse, &Status>,
    shadow: Result<&RunAggregationQueryResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror
            .transactions
            .learn(&primary.transaction, &shadow.transaction);
    }
}

fn learn_begin(
    mirror: &Mirror,
    _: &BeginTransactionRequest,
    primary: Result<&BeginTransactionResponse, &Status>,
    shadow: Result<&BeginTransactionResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror
            .transactions
            .learn(&primary.transaction, &shadow.transaction);
    }
}

fn learn_commit(
    mirror: &Mirror,
    request: &CommitRequest,
    primary: Result<&CommitResponse, &Status>,
    shadow: Result<&CommitResponse, &Status>,
) {
    let (Ok(primary), Ok(shadow)) = (primary, shadow) else {
        return;
    };
    let results = primary
        .mutation_results
        .iter()
        .zip(&shadow.mutation_results);
    for (mutation, (primary, shadow)) in request.mutations.iter().zip(results) {
        // An allocated key is only in the answer.
        let Some(key) = primary.key.as_ref().or_else(|| mutated_key(mutation)) else {
            continue;
        };
        let scope = entity_scope(key, &request.project_id, &request.database_id);
        learn_stamps(
            mirror,
            &scope,
            (primary.version, primary.update_time.as_ref()),
            (shadow.version, shadow.update_time.as_ref()),
        );
        // A mutation that met a conflict left the entity as it was.
        if primary.conflict_detected {
            continue;
        }
        forget_written(mirror, &scope, mutation);
        // Transform results line up with the transforms by position.
        let transformed = mutation
            .property_transforms
            .iter()
            .zip(&primary.transform_results)
            .zip(&shadow.transform_results);
        for ((transform, primary), shadow) in transformed {
            let path = property_path(&transform.property);
            // Whatever the transform stored replaced the property.
            mirror.server_times.forget(&scope, &path);
            if let (
                Some(ValueType::TimestampValue(primary)),
                Some(ValueType::TimestampValue(shadow)),
            ) = (&primary.value_type, &shadow.value_type)
            {
                mirror.server_times.learn(&scope, &path, shadow, primary);
            }
        }
    }
}

/// Forget the server times a mutation replaces: the properties its mask names,
/// or every property when it writes or deletes the whole entity.
fn forget_written(mirror: &Mirror, scope: &str, mutation: &Mutation) {
    match (&mutation.operation, &mutation.property_mask) {
        (Some(mutation::Operation::Delete(_)), _) | (_, None) => {
            mirror.server_times.forget_all(scope)
        }
        (_, Some(mask)) => mask
            .paths
            .iter()
            .for_each(|path| mirror.server_times.forget(scope, &property_path(path))),
    }
}

/// Pair each entity's version and update time on both sides, matched by key.
/// `request` is the project and database the call named.
fn learn_update_times(
    mirror: &Mirror,
    (project, database): (&str, &str),
    primary: &[EntityResult],
    shadow: &[EntityResult],
) {
    let scoped = |result: &EntityResult| {
        let key = result.entity.as_ref()?.key.as_ref()?;
        Some(entity_scope(key, project, database))
    };
    let shadow: HashMap<String, &EntityResult> = shadow
        .iter()
        .filter_map(|result| Some((scoped(result)?, result)))
        .collect();
    for primary in primary {
        let Some(scope) = scoped(primary) else {
            continue;
        };
        if let Some(shadow) = shadow.get(&scope) {
            learn_stamps(
                mirror,
                &scope,
                (primary.version, primary.update_time.as_ref()),
                (shadow.version, shadow.update_time.as_ref()),
            );
        }
    }
}

fn learn_stamps(
    mirror: &Mirror,
    scope: &str,
    (primary_version, primary_time): (i64, Option<&Timestamp>),
    (shadow_version, shadow_time): (i64, Option<&Timestamp>),
) {
    mirror
        .update_times
        .learn_version(scope, primary_version, shadow_version);
    if let (Some(primary), Some(shadow)) = (primary_time, shadow_time) {
        mirror.update_times.learn_time(scope, primary, shadow);
    }
}

// ---------------------------------------------------------------------------
// Restoring: the shadow's own server-set timestamps in its answer, swapped for
// the primary's before the two are compared.

fn restore_lookup(mirror: &Mirror, request: &LookupRequest, response: &mut LookupResponse) {
    let request = (request.project_id.as_str(), request.database_id.as_str());
    response
        .found
        .iter_mut()
        .for_each(|result| restore_result(mirror, request, result));
}

fn restore_query(mirror: &Mirror, request: &RunQueryRequest, response: &mut RunQueryResponse) {
    let request = (request.project_id.as_str(), request.database_id.as_str());
    if let Some(batch) = &mut response.batch {
        batch
            .entity_results
            .iter_mut()
            .for_each(|result| restore_result(mirror, request, result));
    }
}

fn restore_result(mirror: &Mirror, (project, database): (&str, &str), result: &mut EntityResult) {
    let Some(entity) = &mut result.entity else {
        return;
    };
    let Some(scope) = entity
        .key
        .as_ref()
        .map(|key| entity_scope(key, project, database))
    else {
        return;
    };
    restore_properties(mirror, &scope, &mut Vec::new(), &mut entity.properties);
}

/// Only entity values are walked into: a property path never addresses an
/// array element, so no transform stores a server time inside one.
fn restore_properties(
    mirror: &Mirror,
    scope: &str,
    path: &mut Vec<String>,
    properties: &mut HashMap<String, Value>,
) {
    for (name, value) in properties {
        path.push(name.clone());
        match &mut value.value_type {
            Some(ValueType::TimestampValue(time)) => mirror.server_times.restore(scope, path, time),
            Some(ValueType::EntityValue(entity)) => {
                restore_properties(mirror, scope, path, &mut entity.properties)
            }
            _ => {}
        }
        path.pop();
    }
}

// ---------------------------------------------------------------------------
// Views.

/// A key with its last id zeroed: that is the one each backend allocates for
/// an incomplete key. The ids of its ancestors came from the request, so they
/// are compared.
fn without_allocated_id(key: &Key) -> Key {
    let mut key = key.clone();
    if let Some(IdType::Id(id)) = key
        .path
        .last_mut()
        .and_then(|element| element.id_type.as_mut())
    {
        *id = 0;
    }
    key
}

/// A value that compares equal to itself. NaN does not, so a NaN double,
/// however deeply nested, becomes a value with no type, which no backend sends.
fn comparable(value: &Value) -> Value {
    let mut value = value.clone();
    without_nan(&mut value);
    value
}

fn without_nan(value: &mut Value) {
    if matches!(value.value_type, Some(ValueType::DoubleValue(double)) if double.is_nan()) {
        value.value_type = None;
        return;
    }
    match &mut value.value_type {
        Some(ValueType::ArrayValue(array)) => array.values.iter_mut().for_each(without_nan),
        Some(ValueType::EntityValue(entity)) => {
            entity.properties.values_mut().for_each(without_nan)
        }
        _ => {}
    }
}

/// Keys and entities have no order of their own; sort by their rendering so a
/// listing the API returns in no particular order compares as a set.
fn sorted_by_debug<T: std::fmt::Debug>(mut items: Vec<T>) -> Vec<T> {
    items.sort_by_cached_key(|item| format!("{item:?}"));
    items
}

/// The entity of a result, without its version, times, and cursor: those are
/// each backend's own.
fn entity(result: &EntityResult) -> Option<Entity> {
    let mut entity = result.entity.clone()?;
    entity.properties.values_mut().for_each(without_nan);
    Some(entity)
}

#[derive(Debug, PartialEq)]
pub struct LookupView {
    pub transaction: bool,
    pub found: Vec<Entity>,
    pub missing: Vec<Entity>,
    pub deferred: Vec<Key>,
}

fn looked_up(response: &LookupResponse) -> LookupView {
    let entities =
        |results: &[EntityResult]| sorted_by_debug(results.iter().filter_map(entity).collect());
    LookupView {
        transaction: present(&response.transaction),
        found: entities(&response.found),
        missing: entities(&response.missing),
        deferred: sorted_by_debug(response.deferred.clone()),
    }
}

#[derive(Debug, PartialEq)]
pub struct QueryView {
    pub transaction: bool,
    pub entity_result_type: i32,
    pub entities: Vec<Option<Entity>>,
    /// Whether each result came with a cursor a client can resume from.
    pub entity_cursors: Vec<bool>,
    pub skipped_results: i32,
    pub skipped_cursor: bool,
    pub more_results: i32,
    pub end_cursor: bool,
}

fn queried(response: &RunQueryResponse) -> QueryView {
    let batch = response.batch.clone().unwrap_or_default();
    let QueryResultBatch {
        entity_result_type,
        entity_results,
        skipped_results,
        skipped_cursor,
        more_results,
        end_cursor,
        ..
    } = batch;
    QueryView {
        transaction: present(&response.transaction),
        entity_result_type,
        entities: entity_results.iter().map(entity).collect(),
        entity_cursors: entity_results
            .iter()
            .map(|result| present(&result.cursor))
            .collect(),
        skipped_results,
        skipped_cursor: present(&skipped_cursor),
        more_results,
        end_cursor: present(&end_cursor),
    }
}

#[derive(Debug, PartialEq)]
pub struct AggregationView {
    pub transaction: bool,
    pub results: Vec<AggregationResult>,
    pub more_results: i32,
}

fn aggregated(response: &RunAggregationQueryResponse) -> AggregationView {
    let batch = response.batch.clone().unwrap_or_default();
    AggregationView {
        transaction: present(&response.transaction),
        results: batch
            .aggregation_results
            .into_iter()
            .map(|mut result| {
                result
                    .aggregate_properties
                    .values_mut()
                    .for_each(without_nan);
                result
            })
            .collect(),
        more_results: batch.more_results,
    }
}

fn began(response: &BeginTransactionResponse) -> bool {
    present(&response.transaction)
}

/// A mutation result as a client can rely on it. The allocated key is left
/// out: the shadow's copy of the write already carries the id the primary
/// allocated (see [`follow_commit`]), so the shadow allocates nothing and
/// answers with no key. Reads by that key compare what was written. A server
/// timestamp a transform produced is each backend's own clock.
fn mutation_result(result: &MutationResult) -> MutationResult {
    MutationResult {
        key: None,
        version: 0,
        create_time: None,
        update_time: None,
        conflict_detected: result.conflict_detected,
        transform_results: result
            .transform_results
            .iter()
            .map(|value| match value.value_type {
                Some(ValueType::TimestampValue(_)) => Value {
                    value_type: Some(ValueType::TimestampValue(Default::default())),
                    ..value.clone()
                },
                _ => comparable(value),
            })
            .collect(),
    }
}

/// `index_updates` and the commit time are left out: how many index rows a
/// write touches is how a backend stores data, not what it stored.
fn committed(response: &CommitResponse) -> Vec<MutationResult> {
    response
        .mutation_results
        .iter()
        .map(mutation_result)
        .collect()
}

fn allocated(response: &AllocateIdsResponse) -> Vec<Key> {
    response.keys.iter().map(without_allocated_id).collect()
}

fn nothing<T>(_: &T) {}

// ---------------------------------------------------------------------------

#[tonic::async_trait]
impl Datastore for DatastoreShadow {
    async fn lookup(
        &self,
        request: Request<LookupRequest>,
    ) -> Result<Response<LookupResponse>, Status> {
        mirror_unary!(self, lookup, rpc!("Lookup"), request,
            rewrite: rewrite_lookup, learn: learn_lookup, restore: restore_lookup, view: looked_up)
    }

    async fn run_query(
        &self,
        request: Request<RunQueryRequest>,
    ) -> Result<Response<RunQueryResponse>, Status> {
        mirror_unary!(self, run_query, rpc!("RunQuery"), request,
            rewrite: rewrite_query, learn: learn_query, restore: restore_query, view: queried)
    }

    async fn run_aggregation_query(
        &self,
        request: Request<RunAggregationQueryRequest>,
    ) -> Result<Response<RunAggregationQueryResponse>, Status> {
        mirror_unary!(self, run_aggregation_query, rpc!("RunAggregationQuery"), request,
            rewrite: rewrite_aggregation, learn: learn_aggregation, view: aggregated)
    }

    async fn begin_transaction(
        &self,
        request: Request<BeginTransactionRequest>,
    ) -> Result<Response<BeginTransactionResponse>, Status> {
        mirror_unary!(self, begin_transaction, rpc!("BeginTransaction"), request,
            rewrite: rewrite_begin, learn: learn_begin, view: began)
    }

    async fn commit(
        &self,
        request: Request<CommitRequest>,
    ) -> Result<Response<CommitResponse>, Status> {
        mirror_unary!(self, commit, rpc!("Commit"), request,
            rewrite: rewrite_commit, follow: follow_commit, learn: learn_commit,
            view: committed)
    }

    async fn rollback(
        &self,
        request: Request<RollbackRequest>,
    ) -> Result<Response<RollbackResponse>, Status> {
        mirror_unary!(self, rollback, rpc!("Rollback"), request,
            rewrite: rewrite_rollback, learn: nothing_to_learn, view: nothing)
    }

    async fn allocate_ids(
        &self,
        request: Request<AllocateIdsRequest>,
    ) -> Result<Response<AllocateIdsResponse>, Status> {
        mirror_unary!(self, allocate_ids, rpc!("AllocateIds"), request,
            rewrite: as_is, learn: nothing_to_learn, view: allocated)
    }

    async fn reserve_ids(
        &self,
        request: Request<ReserveIdsRequest>,
    ) -> Result<Response<ReserveIdsResponse>, Status> {
        mirror_unary!(self, reserve_ids, rpc!("ReserveIds"), request,
            rewrite: as_is, learn: nothing_to_learn, view: nothing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protos::google::datastore::v1::key::PathElement;

    fn key(kind: &str, id: IdType) -> Key {
        Key {
            partition_id: None,
            path: vec![PathElement {
                kind: kind.into(),
                id_type: Some(id),
            }],
        }
    }

    #[test]
    fn a_scope_tells_projects_and_databases_apart() {
        use crate::protos::google::datastore::v1::PartitionId;
        let in_partition = |project: &str, database: &str| Key {
            partition_id: Some(PartitionId {
                project_id: project.into(),
                database_id: database.into(),
                ..Default::default()
            }),
            ..key("Task", IdType::Name("a".into()))
        };
        let scope = |key: &Key| entity_scope(key, "p", "");
        assert_ne!(
            scope(&in_partition("p", "")),
            scope(&in_partition("p", "other"))
        );
        assert_ne!(scope(&in_partition("p", "")), scope(&in_partition("q", "")));
        // A key the client left unset is the request's project and database.
        assert_eq!(
            scope(&key("Task", IdType::Name("a".into()))),
            scope(&in_partition("p", ""))
        );
    }

    #[test]
    fn property_paths_split_on_unescaped_dots() {
        assert_eq!(property_path("a"), ["a"]);
        assert_eq!(property_path("a.b"), ["a", "b"]);
        assert_eq!(property_path(r"a\.b.c"), ["a.b", "c"]);
        assert_eq!(property_path(r"a\\.b"), [r"a\", "b"]);
    }

    #[test]
    fn allocated_ids_are_compared_as_allocated_not_by_value() {
        let response = |id| AllocateIdsResponse {
            keys: vec![key("Task", IdType::Id(id))],
        };
        assert_eq!(allocated(&response(1)), allocated(&response(2)));
    }

    #[test]
    fn names_are_not_blanked_with_ids() {
        assert_ne!(
            without_allocated_id(&key("Task", IdType::Name("a".into()))),
            without_allocated_id(&key("Task", IdType::Name("b".into())))
        );
    }

    #[test]
    fn only_the_leaf_id_is_blanked_so_a_wrong_parent_still_diverges() {
        let child = |parent, id| Key {
            partition_id: None,
            path: vec![
                PathElement {
                    kind: "Parent".into(),
                    id_type: Some(IdType::Id(parent)),
                },
                PathElement {
                    kind: "Child".into(),
                    id_type: Some(IdType::Id(id)),
                },
            ],
        };
        assert_eq!(
            without_allocated_id(&child(1, 100)),
            without_allocated_id(&child(1, 200))
        );
        assert_ne!(
            without_allocated_id(&child(1, 100)),
            without_allocated_id(&child(2, 200))
        );
    }

    #[test]
    fn a_missing_entity_or_skipped_cursor_diverges() {
        let batch = |cursor: &[u8], skipped_cursor: &[u8]| RunQueryResponse {
            batch: Some(QueryResultBatch {
                entity_results: vec![EntityResult {
                    cursor: cursor.to_vec(),
                    ..Default::default()
                }],
                skipped_cursor: skipped_cursor.to_vec(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(queried(&batch(b"a", b"s")), queried(&batch(b"b", b"t")));
        assert_ne!(queried(&batch(b"a", b"s")), queried(&batch(b"", b"s")));
        assert_ne!(queried(&batch(b"a", b"s")), queried(&batch(b"a", b"")));
    }

    #[test]
    fn nan_compares_equal_to_nan_inside_entities() {
        let with = |d| EntityResult {
            entity: Some(Entity {
                properties: HashMap::from([(
                    "e".to_string(),
                    Value {
                        value_type: Some(ValueType::EntityValue(Entity {
                            properties: HashMap::from([(
                                "d".to_string(),
                                Value {
                                    value_type: Some(ValueType::DoubleValue(d)),
                                    ..Default::default()
                                },
                            )]),
                            ..Default::default()
                        })),
                        ..Default::default()
                    },
                )]),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(entity(&with(f64::NAN)), entity(&with(f64::NAN)));
        assert_ne!(entity(&with(f64::NAN)), entity(&with(0.0)));
    }

    #[test]
    fn lookup_compares_found_entities_as_a_set() {
        let found = |name: &str| EntityResult {
            entity: Some(Entity {
                key: Some(key("Task", IdType::Name(name.into()))),
                ..Default::default()
            }),
            version: name.len() as i64,
            cursor: name.as_bytes().to_vec(),
            ..Default::default()
        };
        let response = |names: [&str; 2]| LookupResponse {
            found: names.into_iter().map(found).collect(),
            ..Default::default()
        };
        assert_eq!(
            looked_up(&response(["a", "bb"])),
            looked_up(&response(["bb", "a"]))
        );
    }

    // What the mirror learns from both answers, and what it then rewrites in
    // the shadow's requests and restores in its answers.

    const PROJECT: &str = "p";

    fn task() -> Key {
        key("Task", IdType::Name("a".into()))
    }

    fn time(seconds: i64) -> Value {
        Value {
            value_type: Some(ValueType::TimestampValue(Timestamp { seconds, nanos: 0 })),
            ..Default::default()
        }
    }

    fn nested(property: &str, value: Value) -> Value {
        Value {
            value_type: Some(ValueType::EntityValue(Entity {
                properties: HashMap::from([(property.to_string(), value)]),
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    /// An update of no properties that sets `property` to the server's time.
    fn stamp(property: &str) -> Mutation {
        use crate::protos::google::datastore::v1::{
            property_transform, PropertyMask, PropertyTransform,
        };
        Mutation {
            operation: Some(mutation::Operation::Update(Entity {
                key: Some(task()),
                ..Default::default()
            })),
            property_mask: Some(PropertyMask::default()),
            property_transforms: vec![PropertyTransform {
                property: property.into(),
                transform_type: Some(property_transform::TransformType::SetToServerValue(
                    property_transform::ServerValue::RequestTime as i32,
                )),
            }],
            ..Default::default()
        }
    }

    /// An upsert through `mask`, or of the whole entity without one.
    fn put(mask: Option<&[&str]>) -> Mutation {
        use crate::protos::google::datastore::v1::PropertyMask;
        Mutation {
            operation: Some(mutation::Operation::Upsert(Entity {
                key: Some(task()),
                ..Default::default()
            })),
            property_mask: mask.map(|paths| PropertyMask {
                paths: paths.iter().map(|path| path.to_string()).collect(),
            }),
            ..Default::default()
        }
    }

    fn written(version: i64, transformed: &[i64]) -> MutationResult {
        MutationResult {
            version,
            transform_results: transformed.iter().copied().map(time).collect(),
            ..Default::default()
        }
    }

    fn commit(
        mirror: &Mirror,
        mutations: Vec<Mutation>,
        primary: Vec<MutationResult>,
        shadow: Vec<MutationResult>,
    ) {
        let request = CommitRequest {
            project_id: PROJECT.into(),
            mutations,
            ..Default::default()
        };
        let response = |mutation_results| CommitResponse {
            mutation_results,
            ..Default::default()
        };
        learn_commit(
            mirror,
            &request,
            Ok(&response(primary)),
            Ok(&response(shadow)),
        );
    }

    /// The property `property` of the entity, as the shadow's lookup answer
    /// reads once restored, when the shadow stored `value` there.
    fn restored(mirror: &Mirror, property: &str, value: Value) -> Value {
        let request = LookupRequest {
            project_id: PROJECT.into(),
            ..Default::default()
        };
        let mut response = LookupResponse {
            found: vec![EntityResult {
                entity: Some(Entity {
                    key: Some(task()),
                    properties: HashMap::from([(property.to_string(), value)]),
                }),
                ..Default::default()
            }],
            ..Default::default()
        };
        restore_lookup(mirror, &request, &mut response);
        let entity = response.found.remove(0).entity.expect("the entity");
        entity.properties[property].clone()
    }

    #[tokio::test]
    async fn a_server_time_is_restored_only_in_the_property_it_was_stamped_in() {
        let mirror = Mirror::unconnected();
        commit(
            &mirror,
            vec![stamp("meta.seen")],
            vec![written(1, &[100])],
            vec![written(2, &[200])],
        );

        let seen = |value| nested("seen", value);
        assert_eq!(restored(&mirror, "meta", seen(time(200))), seen(time(100)));
        assert_eq!(restored(&mirror, "seen", time(200)), time(200));
        assert_eq!(restored(&mirror, "meta", seen(time(201))), seen(time(201)));

        // A mask naming another property keeps it; one naming it replaces it.
        commit(
            &mirror,
            vec![put(Some(&["name"]))],
            vec![written(3, &[])],
            vec![written(4, &[])],
        );
        assert_eq!(restored(&mirror, "meta", seen(time(200))), seen(time(100)));
        commit(
            &mirror,
            vec![put(Some(&["meta"]))],
            vec![written(5, &[])],
            vec![written(6, &[])],
        );
        assert_eq!(restored(&mirror, "meta", seen(time(200))), seen(time(200)));
    }

    #[tokio::test]
    async fn only_a_write_that_landed_replaces_the_entitys_server_times() {
        let conflicted = MutationResult {
            conflict_detected: true,
            ..written(1, &[])
        };
        let delete = Mutation {
            operation: Some(mutation::Operation::Delete(task())),
            ..Default::default()
        };
        let cases = [
            (put(None), written(3, &[]), false),
            (delete, written(3, &[]), false),
            (put(None), conflicted, true),
        ];
        for (mutation, primary, kept) in cases {
            let mirror = Mirror::unconnected();
            commit(
                &mirror,
                vec![stamp("seen")],
                vec![written(1, &[100])],
                vec![written(2, &[200])],
            );
            commit(
                &mirror,
                vec![mutation],
                vec![primary],
                vec![written(4, &[])],
            );
            let expected = if kept { time(100) } else { time(200) };
            assert_eq!(restored(&mirror, "seen", time(200)), expected);
        }
    }

    #[tokio::test]
    async fn a_base_version_or_update_time_is_swapped_for_the_shadows() {
        use mutation::ConflictDetectionStrategy;
        let mirror = Mirror::unconnected();
        let rewritten = |mirror: &Mirror, strategy| {
            let mut request = CommitRequest {
                project_id: PROJECT.into(),
                mutations: vec![Mutation {
                    conflict_detection_strategy: Some(strategy),
                    ..put(None)
                }],
                ..Default::default()
            };
            rewrite_commit(mirror, &mut request);
            request.mutations.remove(0).conflict_detection_strategy
        };

        // Learned from a commit's answer.
        commit(
            &mirror,
            vec![put(None)],
            vec![written(10, &[])],
            vec![written(20, &[])],
        );
        assert_eq!(
            rewritten(&mirror, ConflictDetectionStrategy::BaseVersion(10)),
            Some(ConflictDetectionStrategy::BaseVersion(20))
        );

        // And from a lookup, time and all.
        let found = |version, seconds| LookupResponse {
            found: vec![EntityResult {
                entity: Some(Entity {
                    key: Some(task()),
                    ..Default::default()
                }),
                version,
                update_time: Some(Timestamp { seconds, nanos: 0 }),
                ..Default::default()
            }],
            ..Default::default()
        };
        let request = LookupRequest {
            project_id: PROJECT.into(),
            ..Default::default()
        };
        learn_lookup(&mirror, &request, Ok(&found(30, 3)), Ok(&found(40, 4)));
        assert_eq!(
            rewritten(&mirror, ConflictDetectionStrategy::BaseVersion(30)),
            Some(ConflictDetectionStrategy::BaseVersion(40))
        );
        assert_eq!(
            rewritten(
                &mirror,
                ConflictDetectionStrategy::UpdateTime(Timestamp {
                    seconds: 3,
                    nanos: 0
                })
            ),
            Some(ConflictDetectionStrategy::UpdateTime(Timestamp {
                seconds: 4,
                nanos: 0
            }))
        );
        // In another database it is another entity.
        let mut request = CommitRequest {
            project_id: PROJECT.into(),
            database_id: "other".into(),
            mutations: vec![Mutation {
                conflict_detection_strategy: Some(ConflictDetectionStrategy::BaseVersion(30)),
                ..put(None)
            }],
            ..Default::default()
        };
        rewrite_commit(&mirror, &mut request);
        assert_eq!(
            request.mutations[0].conflict_detection_strategy,
            Some(ConflictDetectionStrategy::BaseVersion(30))
        );
    }

    #[test]
    fn an_incomplete_key_takes_the_id_the_primary_allocated() {
        let insert = |key: Key| Mutation {
            operation: Some(mutation::Operation::Insert(Entity {
                key: Some(key),
                ..Default::default()
            })),
            ..Default::default()
        };
        let incomplete = Key {
            partition_id: None,
            path: vec![PathElement {
                kind: "Task".into(),
                id_type: None,
            }],
        };
        let mut request = CommitRequest {
            mutations: vec![insert(incomplete), insert(task())],
            ..Default::default()
        };
        let allocated = MutationResult {
            key: Some(key("Task", IdType::Id(7))),
            ..Default::default()
        };
        let response = CommitResponse {
            mutation_results: vec![allocated.clone(), allocated],
            ..Default::default()
        };
        follow_commit(&mut request, Ok(&response));
        assert_eq!(request.mutations[0], insert(key("Task", IdType::Id(7))));
        assert_eq!(request.mutations[1], insert(task()));
    }

    #[tokio::test]
    async fn transaction_ids_and_cursors_are_swapped_for_the_shadows() {
        let mirror = Mirror::unconnected();
        let began = |transaction: &[u8]| BeginTransactionResponse {
            transaction: transaction.to_vec(),
        };
        learn_begin(
            &mirror,
            &BeginTransactionRequest::default(),
            Ok(&began(b"p")),
            Ok(&began(b"s")),
        );

        let mut commit = CommitRequest {
            transaction_selector: Some(commit_request::TransactionSelector::Transaction(
                b"p".to_vec(),
            )),
            ..Default::default()
        };
        rewrite_commit(&mirror, &mut commit);
        assert_eq!(
            commit.transaction_selector,
            Some(commit_request::TransactionSelector::Transaction(
                b"s".to_vec()
            ))
        );

        let in_transaction = || {
            Some(ReadOptions {
                consistency_type: Some(read_options::ConsistencyType::Transaction(b"p".to_vec())),
            })
        };
        let mut lookup = LookupRequest {
            read_options: in_transaction(),
            ..Default::default()
        };
        rewrite_lookup(&mirror, &mut lookup);
        assert_eq!(
            lookup
                .read_options
                .and_then(|options| options.consistency_type),
            Some(read_options::ConsistencyType::Transaction(b"s".to_vec()))
        );

        let batch = |end: &[u8]| RunQueryResponse {
            batch: Some(QueryResultBatch {
                end_cursor: end.to_vec(),
                ..Default::default()
            }),
            ..Default::default()
        };
        learn_query(
            &mirror,
            &RunQueryRequest::default(),
            Ok(&batch(b"end-p")),
            Ok(&batch(b"end-s")),
        );
        let mut query = RunQueryRequest {
            read_options: in_transaction(),
            query_type: Some(run_query_request::QueryType::Query(Query {
                start_cursor: b"end-p".to_vec(),
                ..Default::default()
            })),
            ..Default::default()
        };
        rewrite_query(&mirror, &mut query);
        let Some(run_query_request::QueryType::Query(rewritten)) = query.query_type else {
            panic!("the query changed kind");
        };
        assert_eq!(rewritten.start_cursor, b"end-s");

        let mut rollback = RollbackRequest {
            transaction: b"p".to_vec(),
            ..Default::default()
        };
        rewrite_rollback(&mirror, &mut rollback);
        assert_eq!(rollback.transaction, b"s");
    }
}
