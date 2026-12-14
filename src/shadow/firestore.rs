//! The `google.firestore.v1.Firestore` side of the shadow proxy.

use std::collections::HashMap;
use std::sync::Arc;

use prost_types::Timestamp;
use tokio_stream::StreamExt;
use tonic::transport::Channel;
use tonic::{Request, Response, Status, Streaming};

use super::{
    as_is, first_present, nothing_to_learn, present, BoxStream, Mirror, Page, MAX_MESSAGE_SIZE,
};
use crate::local::query::FieldPath;
use crate::protos::google::firestore::v1::firestore_client::FirestoreClient;
use crate::protos::google::firestore::v1::firestore_server::Firestore;
use crate::protos::google::firestore::v1::{
    batch_get_documents_request, batch_get_documents_response, execute_pipeline_request,
    get_document_request, list_documents_request, precondition, run_aggregation_query_request,
    run_query_request, transaction_options, value::ValueType, write, AggregationResult,
    BatchGetDocumentsRequest, BatchGetDocumentsResponse, BatchWriteRequest, BatchWriteResponse,
    BeginTransactionRequest, BeginTransactionResponse, CommitRequest, CommitResponse,
    CreateDocumentRequest, Cursor, DeleteDocumentRequest, Document, DocumentMask,
    ExecutePipelineRequest, ExecutePipelineResponse, GetDocumentRequest, ListCollectionIdsRequest,
    ListCollectionIdsResponse, ListDocumentsRequest, ListDocumentsResponse, ListenRequest,
    ListenResponse, PartitionQueryRequest, PartitionQueryResponse, Precondition, RollbackRequest,
    RunAggregationQueryRequest, RunAggregationQueryResponse, RunQueryRequest, RunQueryResponse,
    TransactionOptions, UpdateDocumentRequest, Value, Write, WriteRequest, WriteResponse,
    WriteResult,
};

/// Fully qualified name of a Firestore RPC, as it appears in the report.
macro_rules! rpc {
    ($name:literal) => {
        concat!("google.firestore.v1.Firestore/", $name)
    };
}

/// Proxies Firestore calls to the primary and mirrors them to the shadow.
pub struct FirestoreShadow {
    mirror: Arc<Mirror>,
}

impl FirestoreShadow {
    pub(crate) fn new(mirror: Arc<Mirror>) -> Self {
        Self { mirror }
    }

    fn primary(&self) -> FirestoreClient<Channel> {
        client(self.mirror.primary.clone())
    }

    fn shadow(&self) -> FirestoreClient<Channel> {
        client(self.mirror.shadow.clone())
    }
}

fn client(channel: Channel) -> FirestoreClient<Channel> {
    FirestoreClient::new(channel)
        .max_decoding_message_size(MAX_MESSAGE_SIZE)
        .max_encoding_message_size(MAX_MESSAGE_SIZE)
}

// ---------------------------------------------------------------------------
// Rewriting the shadow's copy of a request: every opaque value the client got
// from the primary is swapped for the one the shadow minted.

fn rewrite_options(mirror: &Mirror, options: &mut TransactionOptions) {
    if let Some(transaction_options::Mode::ReadWrite(read_write)) = &mut options.mode {
        mirror
            .transactions
            .translate(&mut read_write.retry_transaction);
    }
}

fn rewrite_get(mirror: &Mirror, request: &mut GetDocumentRequest) {
    if let Some(get_document_request::ConsistencySelector::Transaction(id)) =
        &mut request.consistency_selector
    {
        mirror.transactions.translate(id);
    }
}

fn rewrite_list(mirror: &Mirror, request: &mut ListDocumentsRequest) {
    mirror.page_tokens.translate_str(&mut request.page_token);
    if let Some(list_documents_request::ConsistencySelector::Transaction(id)) =
        &mut request.consistency_selector
    {
        mirror.transactions.translate(id);
    }
}

fn rewrite_batch_get(mirror: &Mirror, request: &mut BatchGetDocumentsRequest) {
    use batch_get_documents_request::ConsistencySelector;
    match &mut request.consistency_selector {
        Some(ConsistencySelector::Transaction(id)) => mirror.transactions.translate(id),
        Some(ConsistencySelector::NewTransaction(options)) => rewrite_options(mirror, options),
        _ => {}
    }
}

fn rewrite_begin(mirror: &Mirror, request: &mut BeginTransactionRequest) {
    if let Some(options) = &mut request.options {
        rewrite_options(mirror, options);
    }
}

fn rewrite_commit(mirror: &Mirror, request: &mut CommitRequest) {
    mirror.transactions.translate(&mut request.transaction);
    request
        .writes
        .iter_mut()
        .for_each(|write| rewrite_write(mirror, write));
}

fn rewrite_batch_write(mirror: &Mirror, request: &mut BatchWriteRequest) {
    request
        .writes
        .iter_mut()
        .for_each(|write| rewrite_write(mirror, write));
}

fn rewrite_write(mirror: &Mirror, write: &mut Write) {
    let name = match &write.operation {
        Some(write::Operation::Update(document)) => &document.name,
        Some(write::Operation::Delete(name)) => name,
        Some(write::Operation::Transform(transform)) => &transform.document,
        None => return,
    };
    rewrite_precondition(mirror, name, &mut write.current_document);
}

fn rewrite_update(mirror: &Mirror, request: &mut UpdateDocumentRequest) {
    if let Some(document) = &request.document {
        rewrite_precondition(mirror, &document.name, &mut request.current_document);
    }
}

fn rewrite_delete(mirror: &Mirror, request: &mut DeleteDocumentRequest) {
    rewrite_precondition(mirror, &request.name, &mut request.current_document);
}

/// An update time the client copied from a primary answer, swapped for the
/// shadow's own update time of that document.
fn rewrite_precondition(mirror: &Mirror, name: &str, precondition: &mut Option<Precondition>) {
    if let Some(Precondition {
        condition_type: Some(precondition::ConditionType::UpdateTime(time)),
    }) = precondition
    {
        mirror.update_times.translate_time(name, time);
    }
}

/// A document created without an id gets the id the primary picked on the
/// shadow too, so later calls naming it reach the same document on both sides.
fn follow_create(request: &mut CreateDocumentRequest, primary: Result<&Document, &Status>) {
    if let (true, Ok(created)) = (request.document_id.is_empty(), primary) {
        if let Some((_, id)) = created.name.rsplit_once('/') {
            request.document_id = id.to_string();
        }
    }
}

fn rewrite_rollback(mirror: &Mirror, request: &mut RollbackRequest) {
    mirror.transactions.translate(&mut request.transaction);
}

fn rewrite_query(mirror: &Mirror, request: &mut RunQueryRequest) {
    use run_query_request::ConsistencySelector;
    match &mut request.consistency_selector {
        Some(ConsistencySelector::Transaction(id)) => mirror.transactions.translate(id),
        Some(ConsistencySelector::NewTransaction(options)) => rewrite_options(mirror, options),
        _ => {}
    }
}

fn rewrite_pipeline(mirror: &Mirror, request: &mut ExecutePipelineRequest) {
    use execute_pipeline_request::ConsistencySelector;
    match &mut request.consistency_selector {
        Some(ConsistencySelector::Transaction(id)) => mirror.transactions.translate(id),
        Some(ConsistencySelector::NewTransaction(options)) => rewrite_options(mirror, options),
        _ => {}
    }
}

fn rewrite_aggregation(mirror: &Mirror, request: &mut RunAggregationQueryRequest) {
    use run_aggregation_query_request::ConsistencySelector;
    match &mut request.consistency_selector {
        Some(ConsistencySelector::Transaction(id)) => mirror.transactions.translate(id),
        Some(ConsistencySelector::NewTransaction(options)) => rewrite_options(mirror, options),
        _ => {}
    }
}

fn rewrite_partition(mirror: &Mirror, request: &mut PartitionQueryRequest) {
    mirror.page_tokens.translate_str(&mut request.page_token);
}

fn rewrite_collection_ids(mirror: &Mirror, request: &mut ListCollectionIdsRequest) {
    mirror.page_tokens.translate_str(&mut request.page_token);
}

// ---------------------------------------------------------------------------
// Learning: pair the opaque values both sides answered with.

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

fn learn_list(
    mirror: &Mirror,
    _: &ListDocumentsRequest,
    primary: Result<&ListDocumentsResponse, &Status>,
    shadow: Result<&ListDocumentsResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror.page_tokens.learn(
            primary.next_page_token.as_bytes(),
            shadow.next_page_token.as_bytes(),
        );
        learn_update_times(mirror, &primary.documents, &shadow.documents);
    }
}

/// A document either side answered with: its update time on each side.
fn learn_document<R>(
    mirror: &Mirror,
    _: &R,
    primary: Result<&Document, &Status>,
    shadow: Result<&Document, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        learn_update_times(mirror, [primary], [shadow]);
    }
}

/// An updated document: the fields the update replaced lose their server
/// times, and its update time is paired.
fn learn_update(
    mirror: &Mirror,
    request: &UpdateDocumentRequest,
    primary: Result<&Document, &Status>,
    shadow: Result<&Document, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        forget_written(mirror, &primary.name, request.update_mask.as_ref());
        learn_update_times(mirror, [primary], [shadow]);
    }
}

/// A created document starts with no server times, even under the name of
/// one that was deleted.
fn learn_create(
    mirror: &Mirror,
    _: &CreateDocumentRequest,
    primary: Result<&Document, &Status>,
    shadow: Result<&Document, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror.server_times.forget_all(&primary.name);
        learn_update_times(mirror, [primary], [shadow]);
    }
}

fn learn_delete(
    mirror: &Mirror,
    request: &DeleteDocumentRequest,
    primary: Result<&(), &Status>,
    shadow: Result<&(), &Status>,
) {
    if let (Ok(_), Ok(_)) = (primary, shadow) {
        mirror.server_times.forget_all(&request.name);
    }
}

/// Pair each document's update time on both sides, matched by name, so a
/// precondition the client builds from the primary's can be rewritten.
fn learn_update_times<'a>(
    mirror: &Mirror,
    primary: impl IntoIterator<Item = &'a Document>,
    shadow: impl IntoIterator<Item = &'a Document>,
) {
    let shadow: HashMap<&str, &Timestamp> = shadow
        .into_iter()
        .filter_map(|document| Some((document.name.as_str(), document.update_time.as_ref()?)))
        .collect();
    for document in primary {
        if let (Some(primary), Some(shadow)) =
            (&document.update_time, shadow.get(document.name.as_str()))
        {
            mirror
                .update_times
                .learn_time(&document.name, primary, shadow);
        }
    }
}

fn learn_commit(
    mirror: &Mirror,
    request: &CommitRequest,
    primary: Result<&CommitResponse, &Status>,
    shadow: Result<&CommitResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        learn_writes(
            mirror,
            &request.writes,
            &primary.write_results,
            &shadow.write_results,
            &[],
        );
    }
}

fn learn_batch_write(
    mirror: &Mirror,
    request: &BatchWriteRequest,
    primary: Result<&BatchWriteResponse, &Status>,
    shadow: Result<&BatchWriteResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        // A write the primary refused changed nothing there.
        let failed: Vec<bool> = primary
            .status
            .iter()
            .map(|status| status.code != 0)
            .collect();
        learn_writes(
            mirror,
            &request.writes,
            &primary.write_results,
            &shadow.write_results,
            &failed,
        );
    }
}

/// Each written document's update time, and each `serverTimestamp` a write
/// stored, on both sides. Results line up with writes by position, and a
/// write's transform results with its transforms. `failed` marks the writes of
/// a batch the primary refused; a commit applies all or none.
fn learn_writes(
    mirror: &Mirror,
    writes: &[Write],
    primary: &[WriteResult],
    shadow: &[WriteResult],
    failed: &[bool],
) {
    let results = primary.iter().zip(shadow);
    for (at, (write, (primary, shadow))) in writes.iter().zip(results).enumerate() {
        if failed.get(at).copied().unwrap_or(false) {
            continue;
        }
        let (name, transforms) = match &write.operation {
            Some(write::Operation::Update(document)) => {
                forget_written(mirror, &document.name, write.update_mask.as_ref());
                (&document.name, &write.update_transforms)
            }
            Some(write::Operation::Transform(transform)) => {
                (&transform.document, &transform.field_transforms)
            }
            // A deleted document has no update time to build a precondition
            // on, and no fields left.
            Some(write::Operation::Delete(name)) => {
                mirror.server_times.forget_all(name);
                continue;
            }
            None => continue,
        };
        if let (Some(primary), Some(shadow)) = (&primary.update_time, &shadow.update_time) {
            mirror.update_times.learn_time(name, primary, shadow);
        }
        let transformed = transforms
            .iter()
            .zip(&primary.transform_results)
            .zip(&shadow.transform_results);
        for ((transform, primary), shadow) in transformed {
            let Some(path) = field_path(&transform.field_path) else {
                continue;
            };
            // Whatever the transform stored replaced the field.
            mirror.server_times.forget(name, &path);
            if let (
                Some(ValueType::TimestampValue(primary)),
                Some(ValueType::TimestampValue(shadow)),
            ) = (&primary.value_type, &shadow.value_type)
            {
                mirror.server_times.learn(name, &path, shadow, primary);
            }
        }
    }
}

/// Forget the server times a write replaces: the fields its mask names, or
/// every field when it has no mask and so replaces the whole document.
fn forget_written(mirror: &Mirror, name: &str, mask: Option<&DocumentMask>) {
    match mask {
        Some(mask) => mask
            .field_paths
            .iter()
            .filter_map(|path| field_path(path))
            .for_each(|path| mirror.server_times.forget(name, &path)),
        None => mirror.server_times.forget_all(name),
    }
}

/// A field path's segments. A malformed one makes both backends refuse the
/// write, so it stores nothing to pair.
fn field_path(text: &str) -> Option<Vec<String>> {
    FieldPath::parse(text)
        .ok()
        .map(|path| path.segments().to_vec())
}

fn learn_partition(
    mirror: &Mirror,
    _: &PartitionQueryRequest,
    primary: Result<&PartitionQueryResponse, &Status>,
    shadow: Result<&PartitionQueryResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror.page_tokens.learn(
            primary.next_page_token.as_bytes(),
            shadow.next_page_token.as_bytes(),
        );
    }
}

fn learn_collection_ids(
    mirror: &Mirror,
    _: &ListCollectionIdsRequest,
    primary: Result<&ListCollectionIdsResponse, &Status>,
    shadow: Result<&ListCollectionIdsResponse, &Status>,
) {
    if let (Ok(primary), Ok(shadow)) = (primary, shadow) {
        mirror.page_tokens.learn(
            primary.next_page_token.as_bytes(),
            shadow.next_page_token.as_bytes(),
        );
    }
}

fn learn_batch_get(
    mirror: &Mirror,
    _: &BatchGetDocumentsRequest,
    primary: &[BatchGetDocumentsResponse],
    shadow: &[BatchGetDocumentsResponse],
) {
    mirror.transactions.learn(
        first_present(primary.iter().map(|r| r.transaction.as_slice())),
        first_present(shadow.iter().map(|r| r.transaction.as_slice())),
    );
    learn_update_times(mirror, found(primary), found(shadow));
}

fn found(responses: &[BatchGetDocumentsResponse]) -> impl Iterator<Item = &Document> {
    responses
        .iter()
        .filter_map(|response| match &response.result {
            Some(batch_get_documents_response::Result::Found(document)) => Some(document),
            _ => None,
        })
}

fn learn_query(
    mirror: &Mirror,
    _: &RunQueryRequest,
    primary: &[RunQueryResponse],
    shadow: &[RunQueryResponse],
) {
    mirror.transactions.learn(
        first_present(primary.iter().map(|r| r.transaction.as_slice())),
        first_present(shadow.iter().map(|r| r.transaction.as_slice())),
    );
    learn_update_times(
        mirror,
        primary.iter().filter_map(|r| r.document.as_ref()),
        shadow.iter().filter_map(|r| r.document.as_ref()),
    );
}

fn learn_pipeline(
    mirror: &Mirror,
    _: &ExecutePipelineRequest,
    primary: &[ExecutePipelineResponse],
    shadow: &[ExecutePipelineResponse],
) {
    mirror.transactions.learn(
        first_present(primary.iter().map(|r| r.transaction.as_slice())),
        first_present(shadow.iter().map(|r| r.transaction.as_slice())),
    );
}

fn learn_aggregation(
    mirror: &Mirror,
    _: &RunAggregationQueryRequest,
    primary: &[RunAggregationQueryResponse],
    shadow: &[RunAggregationQueryResponse],
) {
    mirror.transactions.learn(
        first_present(primary.iter().map(|r| r.transaction.as_slice())),
        first_present(shadow.iter().map(|r| r.transaction.as_slice())),
    );
}

// ---------------------------------------------------------------------------
// Restoring: the shadow's own `serverTimestamp` values in its answer, swapped
// for the primary's before the two are compared.

fn restore_document<R>(mirror: &Mirror, _: &R, document: &mut Document) {
    let Document { name, fields, .. } = document;
    restore_fields(mirror, name, &mut Vec::new(), fields);
}

/// Only maps are walked into: a field path never addresses an array element,
/// so no transform stores a server time inside one.
fn restore_fields(
    mirror: &Mirror,
    name: &str,
    path: &mut Vec<String>,
    fields: &mut HashMap<String, Value>,
) {
    for (field, value) in fields {
        path.push(field.clone());
        match &mut value.value_type {
            Some(ValueType::TimestampValue(time)) => mirror.server_times.restore(name, path, time),
            Some(ValueType::MapValue(map)) => restore_fields(mirror, name, path, &mut map.fields),
            _ => {}
        }
        path.pop();
    }
}

fn restore_list(
    mirror: &Mirror,
    request: &ListDocumentsRequest,
    response: &mut ListDocumentsResponse,
) {
    response
        .documents
        .iter_mut()
        .for_each(|document| restore_document(mirror, request, document));
}

fn restore_batch_get(
    mirror: &Mirror,
    request: &BatchGetDocumentsRequest,
    response: &mut BatchGetDocumentsResponse,
) {
    if let Some(batch_get_documents_response::Result::Found(document)) = &mut response.result {
        restore_document(mirror, request, document);
    }
}

fn restore_query(mirror: &Mirror, request: &RunQueryRequest, response: &mut RunQueryResponse) {
    if let Some(document) = &mut response.document {
        restore_document(mirror, request, document);
    }
}

// ---------------------------------------------------------------------------
// Views: what of each answer is compared.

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
        Some(ValueType::MapValue(map)) => map.fields.values_mut().for_each(without_nan),
        _ => {}
    }
}

/// A document without its create and update times, which each backend stamps
/// from its own clock.
fn document(document: &Document) -> Document {
    let mut document = Document {
        create_time: None,
        update_time: None,
        ..document.clone()
    };
    document.fields.values_mut().for_each(without_nan);
    document
}

/// A write result without its update time, and with every timestamp a
/// transform produced blanked: a `serverTimestamp` is each backend's own clock.
fn write_result(result: &WriteResult) -> WriteResult {
    WriteResult {
        update_time: None,
        transform_results: result
            .transform_results
            .iter()
            .map(|value| match value.value_type {
                Some(ValueType::TimestampValue(_)) => Value {
                    value_type: Some(ValueType::TimestampValue(Default::default())),
                },
                _ => comparable(value),
            })
            .collect(),
    }
}

fn nothing<T>(_: &T) {}

fn documents_page(response: &ListDocumentsResponse) -> Page<Document> {
    Page {
        items: response.documents.iter().map(document).collect(),
        more_pages: !response.next_page_token.is_empty(),
    }
}

fn partitions_page(response: &PartitionQueryResponse) -> Page<Cursor> {
    Page {
        items: response
            .partitions
            .iter()
            .map(|cursor| Cursor {
                values: cursor.values.iter().map(comparable).collect(),
                before: cursor.before,
            })
            .collect(),
        more_pages: !response.next_page_token.is_empty(),
    }
}

fn collection_ids_page(response: &ListCollectionIdsResponse) -> Page<String> {
    Page {
        items: response.collection_ids.clone(),
        more_pages: !response.next_page_token.is_empty(),
    }
}

fn began(response: &BeginTransactionResponse) -> bool {
    present(&response.transaction)
}

fn committed(response: &CommitResponse) -> Vec<WriteResult> {
    response.write_results.iter().map(write_result).collect()
}

#[derive(Debug, PartialEq)]
pub struct BatchWriteView {
    pub write_results: Vec<WriteResult>,
    /// Status code per write; messages are free text.
    pub codes: Vec<i32>,
}

fn batch_written(response: &BatchWriteResponse) -> BatchWriteView {
    BatchWriteView {
        write_results: response.write_results.iter().map(write_result).collect(),
        codes: response.status.iter().map(|status| status.code).collect(),
    }
}

#[derive(Debug, PartialEq)]
pub struct BatchGetView {
    pub transaction: bool,
    /// Sorted by name: the API does not promise an order.
    pub found: Vec<Document>,
    pub missing: Vec<String>,
}

fn batch_got(responses: &[BatchGetDocumentsResponse]) -> BatchGetView {
    use batch_get_documents_response::Result as Got;
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for response in responses {
        match &response.result {
            Some(Got::Found(found_document)) => found.push(document(found_document)),
            Some(Got::Missing(name)) => missing.push(name.clone()),
            None => {}
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    missing.sort();
    BatchGetView {
        transaction: responses.iter().any(|r| present(&r.transaction)),
        found,
        missing,
    }
}

/// A query's results, without the progress-only messages in between: how
/// often a backend reports its read time while scanning is its own business.
#[derive(Debug, PartialEq)]
pub struct QueryView {
    pub transaction: bool,
    pub documents: Vec<Document>,
    pub skipped_results: i32,
}

fn queried(responses: &[RunQueryResponse]) -> QueryView {
    QueryView {
        transaction: responses.iter().any(|r| present(&r.transaction)),
        documents: responses
            .iter()
            .filter_map(|r| r.document.as_ref())
            .map(document)
            .collect(),
        skipped_results: responses.iter().map(|r| r.skipped_results).sum(),
    }
}

#[derive(Debug, PartialEq)]
pub struct PipelineView {
    pub transaction: bool,
    pub results: Vec<Document>,
}

fn piped(responses: &[ExecutePipelineResponse]) -> PipelineView {
    PipelineView {
        transaction: responses.iter().any(|r| present(&r.transaction)),
        results: responses
            .iter()
            .flat_map(|r| r.results.iter())
            .map(document)
            .collect(),
    }
}

#[derive(Debug, PartialEq)]
pub struct AggregationView {
    pub transaction: bool,
    pub results: Vec<AggregationResult>,
}

fn aggregated(responses: &[RunAggregationQueryResponse]) -> AggregationView {
    AggregationView {
        transaction: responses.iter().any(|r| present(&r.transaction)),
        results: responses
            .iter()
            .filter_map(|r| r.result.clone())
            .map(|mut result| {
                result.aggregate_fields.values_mut().for_each(without_nan);
                result
            })
            .collect(),
    }
}

// ---------------------------------------------------------------------------

#[tonic::async_trait]
impl Firestore for FirestoreShadow {
    async fn get_document(
        &self,
        request: Request<GetDocumentRequest>,
    ) -> Result<Response<Document>, Status> {
        mirror_unary!(self, get_document, rpc!("GetDocument"), request,
            rewrite: rewrite_get, learn: learn_document, restore: restore_document, view: document)
    }

    async fn list_documents(
        &self,
        request: Request<ListDocumentsRequest>,
    ) -> Result<Response<ListDocumentsResponse>, Status> {
        mirror_unary!(self, list_documents, rpc!("ListDocuments"), request,
            rewrite: rewrite_list, learn: learn_list, restore: restore_list, view: documents_page)
    }

    async fn update_document(
        &self,
        request: Request<UpdateDocumentRequest>,
    ) -> Result<Response<Document>, Status> {
        mirror_unary!(self, update_document, rpc!("UpdateDocument"), request,
            rewrite: rewrite_update, learn: learn_update, restore: restore_document,
            view: document)
    }

    async fn delete_document(
        &self,
        request: Request<DeleteDocumentRequest>,
    ) -> Result<Response<()>, Status> {
        mirror_unary!(self, delete_document, rpc!("DeleteDocument"), request,
            rewrite: rewrite_delete, learn: learn_delete, view: nothing)
    }

    type BatchGetDocumentsStream = BoxStream<BatchGetDocumentsResponse>;

    async fn batch_get_documents(
        &self,
        request: Request<BatchGetDocumentsRequest>,
    ) -> Result<Response<Self::BatchGetDocumentsStream>, Status> {
        mirror_streaming!(self, batch_get_documents, rpc!("BatchGetDocuments"), request,
            rewrite: rewrite_batch_get, learn: learn_batch_get, restore: restore_batch_get,
            view: batch_got)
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
            rewrite: rewrite_commit, learn: learn_commit, view: committed)
    }

    async fn rollback(&self, request: Request<RollbackRequest>) -> Result<Response<()>, Status> {
        mirror_unary!(self, rollback, rpc!("Rollback"), request,
            rewrite: rewrite_rollback, learn: nothing_to_learn, view: nothing)
    }

    type RunQueryStream = BoxStream<RunQueryResponse>;

    async fn run_query(
        &self,
        request: Request<RunQueryRequest>,
    ) -> Result<Response<Self::RunQueryStream>, Status> {
        mirror_streaming!(self, run_query, rpc!("RunQuery"), request,
            rewrite: rewrite_query, learn: learn_query, restore: restore_query, view: queried)
    }

    type ExecutePipelineStream = BoxStream<ExecutePipelineResponse>;

    async fn execute_pipeline(
        &self,
        request: Request<ExecutePipelineRequest>,
    ) -> Result<Response<Self::ExecutePipelineStream>, Status> {
        mirror_streaming!(self, execute_pipeline, rpc!("ExecutePipeline"), request,
            rewrite: rewrite_pipeline, learn: learn_pipeline, view: piped)
    }

    type RunAggregationQueryStream = BoxStream<RunAggregationQueryResponse>;

    async fn run_aggregation_query(
        &self,
        request: Request<RunAggregationQueryRequest>,
    ) -> Result<Response<Self::RunAggregationQueryStream>, Status> {
        mirror_streaming!(self, run_aggregation_query, rpc!("RunAggregationQuery"), request,
            rewrite: rewrite_aggregation, learn: learn_aggregation, view: aggregated)
    }

    async fn partition_query(
        &self,
        request: Request<PartitionQueryRequest>,
    ) -> Result<Response<PartitionQueryResponse>, Status> {
        mirror_unary!(self, partition_query, rpc!("PartitionQuery"), request,
            rewrite: rewrite_partition, learn: learn_partition, view: partitions_page)
    }

    type WriteStream = BoxStream<WriteResponse>;

    /// Passed through unshadowed: a write stream is a conversation whose stream
    /// tokens tie each request to the previous response, so mirroring it means
    /// running a second conversation in lockstep. Not done yet.
    async fn write(
        &self,
        request: Request<Streaming<WriteRequest>>,
    ) -> Result<Response<Self::WriteStream>, Status> {
        self.mirror.report.record_unshadowed(rpc!("Write"));
        let (metadata, _, requests) = request.into_parts();
        let request = self
            .mirror
            .to_primary(&metadata, requests.map_while(Result::ok))
            .await?;
        let response = self.primary().write(request).await?;
        Ok(response.map(|stream| Box::pin(stream) as BoxStream<WriteResponse>))
    }

    type ListenStream = BoxStream<ListenResponse>;

    /// Passed through unshadowed: a listener never ends, and when each side
    /// delivers a change is timing, not contract. Writes the listener observes
    /// still reach the shadow through the RPCs that made them.
    async fn listen(
        &self,
        request: Request<Streaming<ListenRequest>>,
    ) -> Result<Response<Self::ListenStream>, Status> {
        self.mirror.report.record_unshadowed(rpc!("Listen"));
        let (metadata, _, requests) = request.into_parts();
        let request = self
            .mirror
            .to_primary(&metadata, requests.map_while(Result::ok))
            .await?;
        let response = self.primary().listen(request).await?;
        Ok(response.map(|stream| Box::pin(stream) as BoxStream<ListenResponse>))
    }

    async fn list_collection_ids(
        &self,
        request: Request<ListCollectionIdsRequest>,
    ) -> Result<Response<ListCollectionIdsResponse>, Status> {
        mirror_unary!(self, list_collection_ids, rpc!("ListCollectionIds"), request,
            rewrite: rewrite_collection_ids, learn: learn_collection_ids, view: collection_ids_page)
    }

    async fn batch_write(
        &self,
        request: Request<BatchWriteRequest>,
    ) -> Result<Response<BatchWriteResponse>, Status> {
        mirror_unary!(self, batch_write, rpc!("BatchWrite"), request,
            rewrite: rewrite_batch_write, learn: learn_batch_write, view: batch_written)
    }

    async fn create_document(
        &self,
        request: Request<CreateDocumentRequest>,
    ) -> Result<Response<Document>, Status> {
        mirror_unary!(self, create_document, rpc!("CreateDocument"), request,
            rewrite: as_is, follow: follow_create, learn: learn_create,
            restore: restore_document, view: document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protos::google::firestore::v1::{ArrayValue, MapValue};

    fn timestamp(seconds: i64) -> Option<Timestamp> {
        Some(Timestamp { seconds, nanos: 0 })
    }

    #[test]
    fn documents_compare_without_their_clock_stamps() {
        let at = |seconds| Document {
            name: "projects/p/databases/(default)/documents/c/d".into(),
            create_time: timestamp(seconds),
            update_time: timestamp(seconds),
            ..Default::default()
        };
        assert_eq!(document(&at(1)), document(&at(2)));
    }

    #[test]
    fn server_timestamps_are_blanked_but_other_transform_results_are_kept() {
        let result = |seconds, n| WriteResult {
            update_time: timestamp(seconds),
            transform_results: vec![
                Value {
                    value_type: Some(ValueType::TimestampValue(Timestamp { seconds, nanos: 0 })),
                },
                Value {
                    value_type: Some(ValueType::IntegerValue(n)),
                },
            ],
        };
        assert_eq!(write_result(&result(1, 5)), write_result(&result(2, 5)));
        assert_ne!(write_result(&result(1, 5)), write_result(&result(1, 6)));
    }

    #[test]
    fn a_query_compares_its_documents_not_its_progress_messages() {
        let found = RunQueryResponse {
            document: Some(Document {
                name: "d".into(),
                ..Default::default()
            }),
            read_time: timestamp(1),
            ..Default::default()
        };
        let progress = RunQueryResponse {
            read_time: timestamp(2),
            ..Default::default()
        };
        assert_eq!(queried(&[found.clone()]), queried(&[progress, found]));
    }

    #[test]
    fn whether_a_transaction_was_returned_counts_but_its_bytes_do_not() {
        let with = |id: &[u8]| BeginTransactionResponse {
            transaction: id.to_vec(),
        };
        assert_eq!(began(&with(b"a")), began(&with(b"b")));
        assert_ne!(began(&with(b"a")), began(&with(b"")));
    }

    #[test]
    fn nan_compares_equal_to_nan_at_any_depth() {
        let double = |d| Value {
            value_type: Some(ValueType::DoubleValue(d)),
        };
        let with = |d| Document {
            fields: HashMap::from([(
                "m".to_string(),
                Value {
                    value_type: Some(ValueType::MapValue(MapValue {
                        fields: HashMap::from([(
                            "a".to_string(),
                            Value {
                                value_type: Some(ValueType::ArrayValue(ArrayValue {
                                    values: vec![double(d)],
                                })),
                            },
                        )]),
                    })),
                },
            )]),
            ..Default::default()
        };
        assert_eq!(document(&with(f64::NAN)), document(&with(f64::NAN)));
        assert_ne!(document(&with(f64::NAN)), document(&with(1.0)));
        assert_ne!(document(&with(f64::NAN)), document(&with(f64::INFINITY)));
    }

    #[test]
    fn batch_get_ignores_the_order_documents_arrive_in() {
        let found = |name: &str| BatchGetDocumentsResponse {
            result: Some(batch_get_documents_response::Result::Found(Document {
                name: name.into(),
                ..Default::default()
            })),
            ..Default::default()
        };
        assert_eq!(
            batch_got(&[found("a"), found("b")]),
            batch_got(&[found("b"), found("a")])
        );
    }

    // What the mirror learns from both answers, and what it then rewrites in
    // the shadow's requests and restores in its answers.

    const NAME: &str = "projects/p/databases/(default)/documents/c/d";

    fn time(seconds: i64) -> Value {
        Value {
            value_type: Some(ValueType::TimestampValue(Timestamp { seconds, nanos: 0 })),
        }
    }

    fn map(fields: [(&str, Value); 1]) -> Value {
        Value {
            value_type: Some(ValueType::MapValue(MapValue {
                fields: fields.map(|(name, value)| (name.to_string(), value)).into(),
            })),
        }
    }

    /// A write of no fields that sets `path` to the server's time.
    fn stamp(path: &str) -> Write {
        use crate::protos::google::firestore::v1::document_transform::{
            field_transform, FieldTransform,
        };
        Write {
            operation: Some(write::Operation::Update(Document {
                name: NAME.into(),
                ..Default::default()
            })),
            update_mask: Some(DocumentMask::default()),
            update_transforms: vec![FieldTransform {
                field_path: path.into(),
                transform_type: Some(field_transform::TransformType::SetToServerValue(
                    field_transform::ServerValue::RequestTime as i32,
                )),
            }],
            ..Default::default()
        }
    }

    /// A write of `fields` through `mask`, or of the whole document without one.
    fn put(mask: Option<&[&str]>) -> Write {
        Write {
            operation: Some(write::Operation::Update(Document {
                name: NAME.into(),
                ..Default::default()
            })),
            update_mask: mask.map(|paths| DocumentMask {
                field_paths: paths.iter().map(|path| path.to_string()).collect(),
            }),
            ..Default::default()
        }
    }

    fn written(update: i64, transformed: &[i64]) -> WriteResult {
        WriteResult {
            update_time: timestamp(update),
            transform_results: transformed.iter().copied().map(time).collect(),
        }
    }

    /// Commit `writes`, the primary answering with `primary` and the shadow
    /// with `shadow`.
    fn commit(
        mirror: &Mirror,
        writes: Vec<Write>,
        primary: Vec<WriteResult>,
        shadow: Vec<WriteResult>,
    ) {
        let response = |write_results| CommitResponse {
            write_results,
            ..Default::default()
        };
        let request = CommitRequest {
            writes,
            ..Default::default()
        };
        learn_commit(
            mirror,
            &request,
            Ok(&response(primary)),
            Ok(&response(shadow)),
        );
    }

    /// The field `field` of the document, as the shadow's answer reads once
    /// restored, when the shadow stored `value` there.
    fn restored(mirror: &Mirror, field: &str, value: Value) -> Value {
        let mut document = Document {
            name: NAME.into(),
            fields: HashMap::from([(field.to_string(), value)]),
            ..Default::default()
        };
        restore_document(mirror, &(), &mut document);
        document.fields.remove(field).expect("the field")
    }

    #[tokio::test]
    async fn a_server_time_is_restored_only_in_the_field_it_was_stamped_in() {
        let mirror = Mirror::unconnected();
        commit(
            &mirror,
            vec![stamp("meta.seen")],
            vec![written(1, &[100])],
            vec![written(2, &[200])],
        );

        let seen = |value| map([("seen", value)]);
        assert_eq!(restored(&mirror, "meta", seen(time(200))), seen(time(100)));
        // Another field, or another time in the same one, is left alone.
        assert_eq!(restored(&mirror, "seen", time(200)), time(200));
        assert_eq!(restored(&mirror, "meta", seen(time(201))), seen(time(201)));

        // A write through a mask naming the field replaces it.
        commit(
            &mirror,
            vec![put(Some(&["meta"]))],
            vec![written(3, &[])],
            vec![written(4, &[])],
        );
        assert_eq!(restored(&mirror, "meta", seen(time(200))), seen(time(200)));
    }

    #[tokio::test]
    async fn a_mask_naming_another_field_keeps_the_server_time() {
        let mirror = Mirror::unconnected();
        commit(
            &mirror,
            vec![stamp("seen")],
            vec![written(1, &[100])],
            vec![written(2, &[200])],
        );
        commit(
            &mirror,
            vec![put(Some(&["name"]))],
            vec![written(3, &[])],
            vec![written(4, &[])],
        );
        assert_eq!(restored(&mirror, "seen", time(200)), time(100));
    }

    #[tokio::test]
    async fn replacing_or_deleting_the_document_forgets_its_server_times() {
        let replacements: [&dyn Fn(&Mirror); 5] = [
            &|mirror| {
                commit(
                    mirror,
                    vec![put(None)],
                    vec![written(3, &[])],
                    vec![written(4, &[])],
                )
            },
            &|mirror| {
                let delete = Write {
                    operation: Some(write::Operation::Delete(NAME.into())),
                    ..Default::default()
                };
                commit(
                    mirror,
                    vec![delete],
                    vec![written(0, &[])],
                    vec![written(0, &[])],
                )
            },
            &|mirror| {
                let document = Document {
                    name: NAME.into(),
                    update_time: timestamp(3),
                    ..Default::default()
                };
                let request = UpdateDocumentRequest::default();
                learn_update(mirror, &request, Ok(&document), Ok(&document));
            },
            &|mirror| {
                let document = Document {
                    name: NAME.into(),
                    ..Default::default()
                };
                let request = CreateDocumentRequest::default();
                learn_create(mirror, &request, Ok(&document), Ok(&document));
            },
            &|mirror| {
                let request = DeleteDocumentRequest {
                    name: NAME.into(),
                    ..Default::default()
                };
                learn_delete(mirror, &request, Ok(&()), Ok(&()));
            },
        ];
        for replace in replacements {
            let mirror = Mirror::unconnected();
            commit(
                &mirror,
                vec![stamp("seen")],
                vec![written(1, &[100])],
                vec![written(2, &[200])],
            );
            replace(&mirror);
            assert_eq!(restored(&mirror, "seen", time(200)), time(200));
        }
    }

    #[tokio::test]
    async fn a_write_the_primary_refused_in_a_batch_pairs_nothing() {
        use crate::protos::google::rpc::Status as RpcStatus;
        let mirror = Mirror::unconnected();
        let request = BatchWriteRequest {
            writes: vec![stamp("a"), stamp("b")],
            ..Default::default()
        };
        let response = |status: [i32; 2], seen| BatchWriteResponse {
            write_results: vec![written(1, &[seen]), written(1, &[seen])],
            status: status
                .map(|code| RpcStatus {
                    code,
                    ..Default::default()
                })
                .into(),
        };
        learn_batch_write(
            &mirror,
            &request,
            Ok(&response([0, 9], 100)),
            Ok(&response([0, 0], 200)),
        );
        assert_eq!(restored(&mirror, "a", time(200)), time(100));
        assert_eq!(restored(&mirror, "b", time(200)), time(200));
    }

    #[tokio::test]
    async fn an_update_time_precondition_is_swapped_for_the_shadows() {
        let mirror = Mirror::unconnected();
        let guarded = |seconds| {
            Some(Precondition {
                condition_type: timestamp(seconds).map(precondition::ConditionType::UpdateTime),
            })
        };

        // Learned from a commit's answer.
        commit(
            &mirror,
            vec![put(None)],
            vec![written(10, &[])],
            vec![written(20, &[])],
        );
        let mut request = CommitRequest {
            writes: vec![Write {
                current_document: guarded(10),
                ..put(None)
            }],
            ..Default::default()
        };
        rewrite_commit(&mirror, &mut request);
        assert_eq!(request.writes[0].current_document, guarded(20));
        let mut request = DeleteDocumentRequest {
            name: NAME.into(),
            current_document: guarded(10),
            ..Default::default()
        };
        rewrite_delete(&mirror, &mut request);
        assert_eq!(request.current_document, guarded(20));

        // And from a read.
        let at = |seconds| Document {
            name: NAME.into(),
            update_time: timestamp(seconds),
            ..Default::default()
        };
        learn_document(
            &mirror,
            &GetDocumentRequest::default(),
            Ok(&at(30)),
            Ok(&at(40)),
        );
        let mut request = UpdateDocumentRequest {
            document: Some(at(0)),
            current_document: guarded(30),
            ..Default::default()
        };
        rewrite_update(&mirror, &mut request);
        assert_eq!(request.current_document, guarded(40));
        // A time the mirror never saw is left for the shadow to refuse.
        let mut request = BatchWriteRequest {
            writes: vec![Write {
                current_document: guarded(50),
                ..put(None)
            }],
            ..Default::default()
        };
        rewrite_batch_write(&mirror, &mut request);
        assert_eq!(request.writes[0].current_document, guarded(50));
    }

    #[tokio::test]
    async fn transaction_ids_and_page_tokens_are_swapped_for_the_shadows() {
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
        let retry = || TransactionOptions {
            mode: Some(transaction_options::Mode::ReadWrite(
                transaction_options::ReadWrite {
                    retry_transaction: b"p".to_vec(),
                    ..Default::default()
                },
            )),
        };
        let retried = |options: &TransactionOptions| match &options.mode {
            Some(transaction_options::Mode::ReadWrite(read_write)) => {
                read_write.retry_transaction.clone()
            }
            _ => Vec::new(),
        };

        let mut commit = CommitRequest {
            transaction: b"p".to_vec(),
            ..Default::default()
        };
        rewrite_commit(&mirror, &mut commit);
        assert_eq!(commit.transaction, b"s");

        let mut begin = BeginTransactionRequest {
            options: Some(retry()),
            ..Default::default()
        };
        rewrite_begin(&mirror, &mut begin);
        assert_eq!(retried(&begin.options.unwrap()), b"s");

        let mut get = GetDocumentRequest {
            consistency_selector: Some(get_document_request::ConsistencySelector::Transaction(
                b"p".to_vec(),
            )),
            ..Default::default()
        };
        rewrite_get(&mirror, &mut get);
        assert_eq!(
            get.consistency_selector,
            Some(get_document_request::ConsistencySelector::Transaction(
                b"s".to_vec()
            ))
        );

        let mut query = RunQueryRequest {
            consistency_selector: Some(run_query_request::ConsistencySelector::NewTransaction(
                retry(),
            )),
            ..Default::default()
        };
        rewrite_query(&mirror, &mut query);
        let Some(run_query_request::ConsistencySelector::NewTransaction(options)) =
            &query.consistency_selector
        else {
            panic!("the selector changed kind");
        };
        assert_eq!(retried(options), b"s");

        let mut rollback = RollbackRequest {
            transaction: b"p".to_vec(),
            ..Default::default()
        };
        rewrite_rollback(&mirror, &mut rollback);
        assert_eq!(rollback.transaction, b"s");

        let page = |token: &str| ListDocumentsResponse {
            next_page_token: token.into(),
            ..Default::default()
        };
        learn_list(
            &mirror,
            &ListDocumentsRequest::default(),
            Ok(&page("next-p")),
            Ok(&page("next-s")),
        );
        let mut list = ListDocumentsRequest {
            page_token: "next-p".into(),
            ..Default::default()
        };
        rewrite_list(&mirror, &mut list);
        assert_eq!(list.page_token, "next-s");
    }

    #[test]
    fn a_create_without_an_id_takes_the_primarys() {
        let created = Document {
            name: format!("{NAME}/sub/picked"),
            ..Default::default()
        };
        let create = |id: &str| CreateDocumentRequest {
            document_id: id.into(),
            ..Default::default()
        };
        let mut request = create("");
        follow_create(&mut request, Ok(&created));
        assert_eq!(request.document_id, "picked");
        let mut request = create("chosen");
        follow_create(&mut request, Ok(&created));
        assert_eq!(request.document_id, "chosen");
    }
}
