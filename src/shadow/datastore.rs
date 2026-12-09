//! The `google.datastore.v1.Datastore` side of the shadow proxy.

use std::sync::Arc;

use tonic::transport::Channel;
use tonic::{Request, Response, Status};

use super::{as_is, nothing_to_learn, present, Mirror};
use crate::protos::google::datastore::v1::datastore_client::DatastoreClient;
use crate::protos::google::datastore::v1::datastore_server::Datastore;
use crate::protos::google::datastore::v1::{
    aggregation_query, commit_request, key::path_element::IdType, read_options,
    run_aggregation_query_request, run_query_request, transaction_options, AggregationResult,
    AllocateIdsRequest, AllocateIdsResponse, BeginTransactionRequest, BeginTransactionResponse,
    CommitRequest, CommitResponse, Entity, EntityResult, Key, LookupRequest, LookupResponse,
    MutationResult, Query, QueryResultBatch, ReadOptions, ReserveIdsRequest, ReserveIdsResponse,
    RollbackRequest, RollbackResponse, RunAggregationQueryRequest, RunAggregationQueryResponse,
    RunQueryRequest, RunQueryResponse, TransactionOptions, Value,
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
        DatastoreClient::new(self.mirror.primary.clone())
    }

    fn shadow(&self) -> DatastoreClient<Channel> {
        DatastoreClient::new(self.mirror.shadow.clone())
    }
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
    match &mut request.transaction_selector {
        Some(TransactionSelector::Transaction(id)) => mirror.transactions.translate(id),
        Some(TransactionSelector::SingleUseTransaction(options)) => {
            rewrite_options(mirror, options)
        }
        None => {}
    }
}

fn rewrite_rollback(mirror: &Mirror, request: &mut RollbackRequest) {
    mirror.transactions.translate(&mut request.transaction);
}

// ---------------------------------------------------------------------------
// Learning.

fn learn_lookup(
    mirror: &Mirror,
    primary: Result<&LookupResponse, &Status>,
    shadow: Result<&LookupResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror
            .transactions
            .learn(&primary.transaction, &shadow.transaction);
    }
}

fn learn_query(
    mirror: &Mirror,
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
    }
}

fn learn_aggregation(
    mirror: &Mirror,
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
    primary: Result<&BeginTransactionResponse, &Status>,
    shadow: Result<&BeginTransactionResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror
            .transactions
            .learn(&primary.transaction, &shadow.transaction);
    }
}

// ---------------------------------------------------------------------------
// Views.

/// A key with its auto-allocated ids zeroed: each backend allocates its own.
fn without_allocated_ids(key: &Key) -> Key {
    let mut key = key.clone();
    for element in &mut key.path {
        if let Some(IdType::Id(id)) = &mut element.id_type {
            *id = 0;
        }
    }
    key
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
    result.entity.clone()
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
    pub skipped_results: i32,
    pub more_results: i32,
    pub end_cursor: bool,
}

fn queried(response: &RunQueryResponse) -> QueryView {
    let batch = response.batch.clone().unwrap_or_default();
    let QueryResultBatch {
        entity_result_type,
        entity_results,
        skipped_results,
        more_results,
        end_cursor,
        ..
    } = batch;
    QueryView {
        transaction: present(&response.transaction),
        entity_result_type,
        entities: entity_results.iter().map(entity).collect(),
        skipped_results,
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
        results: batch.aggregation_results,
        more_results: batch.more_results,
    }
}

fn began(response: &BeginTransactionResponse) -> bool {
    present(&response.transaction)
}

/// A mutation result as a client can rely on it: the key only says *that* an
/// id was allocated, and a server timestamp a transform produced is each
/// backend's own clock.
fn mutation_result(result: &MutationResult) -> MutationResult {
    use crate::protos::google::datastore::v1::value::ValueType;
    MutationResult {
        key: result.key.as_ref().map(without_allocated_ids),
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
                _ => value.clone(),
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
    response.keys.iter().map(without_allocated_ids).collect()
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
            rewrite: rewrite_lookup, learn: learn_lookup, view: looked_up)
    }

    async fn run_query(
        &self,
        request: Request<RunQueryRequest>,
    ) -> Result<Response<RunQueryResponse>, Status> {
        mirror_unary!(self, run_query, rpc!("RunQuery"), request,
            rewrite: rewrite_query, learn: learn_query, view: queried)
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
            rewrite: rewrite_commit, learn: nothing_to_learn, view: committed)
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
    fn allocated_ids_are_compared_as_allocated_not_by_value() {
        let response = |id| AllocateIdsResponse {
            keys: vec![key("Task", IdType::Id(id))],
        };
        assert_eq!(allocated(&response(1)), allocated(&response(2)));
    }

    #[test]
    fn names_are_not_blanked_with_ids() {
        assert_ne!(
            without_allocated_ids(&key("Task", IdType::Name("a".into()))),
            without_allocated_ids(&key("Task", IdType::Name("b".into())))
        );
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
}
