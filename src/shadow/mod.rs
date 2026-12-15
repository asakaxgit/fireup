//! `fireup shadow` — a proxy that tests Fireup against live traffic.
//!
//! An application points its SDK at the proxy instead of at its usual backend.
//! The proxy forwards every Firestore and Datastore call to that backend (the
//! **primary**) and answers with the primary's response, unchanged. It also
//! sends the same call to a second backend (the **shadow**, normally
//! `fireup local`), compares the two answers, and records every disagreement in
//! a [`Report`]. The application only ever sees the primary, so a shadow that
//! is wrong, slow, or down cannot break it.
//!
//! Comparing two independent backends takes more than byte equality:
//!
//! * **Opaque values are paired, not compared.** Each side mints its own
//!   transaction ids, page tokens, and query cursors. When both answer with one,
//!   the proxy remembers which shadow value goes with which primary value
//!   ([`Correspondence`]), and rewrites the primary's value into the shadow's
//!   own when the client hands it back in a later call. Without that, the first
//!   transaction would make every following call in it diverge.
//! * **The shadow follows the primary's choices.** An id the primary picked
//!   for a new document or entity goes into the shadow's copy of the write.
//!   Update times and versions are paired per document ([`Stamps`]), so a
//!   precondition the client copied from a primary answer reaches the shadow
//!   with the shadow's own. A `serverTimestamp` the shadow stored is swapped
//!   for the primary's before a later read is compared.
//! * **Answers are compared through a view** that leaves out what a client
//!   cannot rely on to be equal: commit and read times, document versions,
//!   execution statistics, and the bytes of opaque values (their *presence* is
//!   kept, because "no more pages" is part of the contract). See the `view`
//!   functions in [`firestore`] and [`datastore`].
//! * **Errors are compared by status code only.** Status messages are free text.
//!
//! The client gets its answer as soon as the primary gives it; the shadow's
//! copy of the call runs in the background, so a slow shadow never delays the
//! client. Background calls keep the client's order where it has one: each
//! waits for every shadow call that was still running when its request arrived
//! (see [`Backlog`]). A shadow that does not answer within the configured
//! timeout is reported as diverging.
//!
//! What is not shadowed: the bidirectional `Listen` and `Write` streams are
//! passed straight through to the primary and counted as unshadowed, and
//! HTTP/1.1 connections (the Auth REST surface, health checks) are relayed to
//! a plaintext primary byte for byte.
//!
//! The primary can be production Firestore. See [`upstream`] for how it is
//! dialled over TLS and how the proxy gives it real credentials while the
//! shadow keeps the client's.

/// Mirror one unary RPC on a proxy that has `primary()`, `shadow()` and
/// `mirror`.
///
/// `rewrite` adapts the shadow's copy of the request (swapping in its own
/// transaction ids and tokens), and the optional `follow` copies into it what
/// the primary's answer settled, such as an id the primary picked. `learn`
/// sees the request and both raw answers so it can pair the opaque values and
/// stamps they carry, the optional `restore` swaps the shadow's own stamps in
/// its answer for the primary's, and `view` is what gets compared. The client
/// gets the primary's answer as soon as there is one; the shadow's copy is
/// rewritten, sent and compared in the background, after the shadow calls it
/// may depend on.
macro_rules! mirror_unary {
    ($proxy:expr, $rpc:ident, $method:expr, $request:expr,
     rewrite: $rewrite:expr, $(follow: $follow:expr,)? learn: $learn:expr,
     $(restore: $restore:expr,)? view: $view:expr $(,)?) => {{
        let proxy = $proxy;
        let (metadata, _, message) = $request.into_parts();
        let after = proxy.mirror.backlog.running();

        let to_primary = proxy.mirror.to_primary(&metadata, message.clone()).await?;
        let mut primary = proxy.primary();
        let answer = primary.$rpc(to_primary).await;

        if let Some(ticket) = proxy.mirror.admit($method) {
            let mirror = proxy.mirror.clone();
            let mut shadow = proxy.shadow();
            let primary = answer
                .as_ref()
                .map(|response| response.get_ref().clone())
                .map_err(tonic::Status::clone);
            tokio::spawn(async move {
                let _ticket = ticket;
                $crate::shadow::finished(after).await;
                let mut shadowed = message.clone();
                $rewrite(&*mirror, &mut shadowed);
                $($follow(&mut shadowed, primary.as_ref());)?
                // Only changed when there is a `restore`.
                #[allow(unused_mut)]
                let mut shadow = mirror
                    .within_timeout(shadow.$rpc($crate::shadow::outgoing(&metadata, shadowed)))
                    .await;

                $learn(
                    &*mirror,
                    &message,
                    primary.as_ref(),
                    shadow.as_ref().map(tonic::Response::get_ref),
                );
                $(if let Ok(answer) = &mut shadow {
                    $restore(&*mirror, &message, answer.get_mut());
                })?
                mirror.compare(
                    $method,
                    &message,
                    primary.as_ref(),
                    shadow.as_ref().map(tonic::Response::get_ref),
                    $view,
                );
            });
        }
        answer
    }};
}

/// [`mirror_unary!`] for a server-streaming RPC. The primary's stream is read
/// to the end and replayed to the client; in the background the shadow's is
/// read too, and the two are compared as a whole. `learn` sees every item each
/// side sent, including those before an error, and `restore` sees each of the
/// shadow's items.
macro_rules! mirror_streaming {
    ($proxy:expr, $rpc:ident, $method:expr, $request:expr,
     rewrite: $rewrite:expr, learn: $learn:expr, $(restore: $restore:expr,)?
     view: $view:expr $(,)?) => {{
        let proxy = $proxy;
        let (metadata, _, message) = $request.into_parts();
        let after = proxy.mirror.backlog.running();

        let to_primary = proxy.mirror.to_primary(&metadata, message.clone()).await?;
        let mut primary = proxy.primary();
        let answer = $crate::shadow::collect(primary.$rpc(to_primary)).await;

        if let Some(ticket) = proxy.mirror.admit($method) {
            let mirror = proxy.mirror.clone();
            let mut shadow = proxy.shadow();
            let primary = answer
                .as_ref()
                .map($crate::shadow::Collected::detached)
                .map_err(tonic::Status::clone);
            tokio::spawn(async move {
                let _ticket = ticket;
                $crate::shadow::finished(after).await;
                let mut shadowed = message.clone();
                $rewrite(&*mirror, &mut shadowed);
                // Only changed when there is a `restore`.
                #[allow(unused_mut)]
                let mut shadow = mirror
                    .within_timeout($crate::shadow::collect(
                        shadow.$rpc($crate::shadow::outgoing(&metadata, shadowed)),
                    ))
                    .await;

                $learn(
                    &*mirror,
                    &message,
                    primary.as_ref().map_or(&[][..], |c| c.items.as_slice()),
                    shadow.as_ref().map_or(&[][..], |c| c.items.as_slice()),
                );
                $(if let Ok(collected) = &mut shadow {
                    for item in &mut collected.items {
                        $restore(&*mirror, &message, item);
                    }
                })?
                mirror.compare(
                    $method,
                    &message,
                    primary
                        .as_ref()
                        .and_then($crate::shadow::Collected::outcome),
                    shadow.as_ref().and_then($crate::shadow::Collected::outcome),
                    $view,
                );
            });
        }
        $crate::shadow::replay(answer)
    }};
}

pub mod datastore;
pub mod firestore;
pub mod report;
pub mod tokens;
pub mod upstream;

use std::fmt::Debug;
use std::future::Future;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tokio_stream::Stream;
use tonic::metadata::MetadataMap;
use tonic::transport::Channel;
use tonic::{Extensions, Request, Response, Status, Streaming};
use tracing::{debug, info, warn};

pub use datastore::DatastoreShadow;
pub use firestore::FirestoreShadow;
pub use report::{Divergence, Report, Summary};
pub use tokens::{Correspondence, ServerTimes, Stamps};
pub use upstream::Upstream;

use crate::protos::google::datastore::v1::datastore_server::DatastoreServer;
use crate::protos::google::firestore::v1::firestore_server::FirestoreServer;

/// Default port for the proxy: next to `fireup local`'s 4589.
pub const DEFAULT_PORT: u16 = 4590;

/// Default for how long the shadow may take to answer one call.
pub const DEFAULT_SHADOW_TIMEOUT: Duration = Duration::from_secs(30);

/// Request headers that describe how *this* hop is encoded rather than what
/// the caller asked for. The proxy re-encodes each call itself, so passing the
/// client's values on would promise the upstream something the proxy cannot
/// decode.
const HOP_HEADERS: [&str; 2] = ["grpc-encoding", "grpc-accept-encoding"];

/// How long [`RunningShadow::shutdown`] lets in-flight calls finish.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

/// How many shadow calls may be running in the background at once. Past this
/// the shadow is too far behind to keep up, and further calls go to the primary
/// only, counted as unshadowed, rather than queueing without bound.
pub const SHADOW_BACKLOG: usize = 1_024;

/// Largest message the proxy accepts or sends, in either direction. Tonic's
/// 4 MiB default would refuse calls the backends accept, so this is set well
/// above what the public APIs carry and leaves the real limits to the backends;
/// it only bounds what the proxy buffers.
pub const MAX_MESSAGE_SIZE: usize = 256 * 1024 * 1024;

/// Where the proxy listens and what it sits in front of.
#[derive(Debug, Clone)]
pub struct ShadowConfig {
    /// Address the proxy binds. Port 0 asks the OS for a free one.
    pub addr: SocketAddr,
    /// The backend whose answers the client receives: `host:port`, or
    /// `https://host[:port]` for production Firestore.
    pub primary: String,
    /// The backend under test, in the same form.
    pub shadow: String,
    /// Shell command that prints an OAuth access token. When set, the
    /// primary's `authorization` is `Bearer <token>` instead of the client's.
    pub primary_token_command: Option<String>,
    /// Sent to the primary as `x-goog-user-project`.
    pub primary_quota_project: Option<String>,
    /// Bind a non-loopback `addr` even with a token command. Without this,
    /// [`spawn`] refuses: anyone who can reach the port would act on the
    /// primary as the token's principal.
    pub allow_non_loopback: bool,
    /// Append each divergence to this JSON Lines file as it happens.
    pub report_path: Option<PathBuf>,
    /// How long the shadow may take to answer one call before it counts as
    /// diverging.
    pub shadow_timeout: Duration,
}

impl ShadowConfig {
    pub fn new(addr: SocketAddr, primary: impl Into<String>, shadow: impl Into<String>) -> Self {
        Self {
            addr,
            primary: primary.into(),
            shadow: shadow.into(),
            primary_token_command: None,
            primary_quota_project: None,
            allow_non_loopback: false,
            report_path: None,
            shadow_timeout: DEFAULT_SHADOW_TIMEOUT,
        }
    }
}

/// What the Firestore and Datastore proxies share: both upstreams, the
/// opaque-value pairings, and the report.
pub(crate) struct Mirror {
    primary: Channel,
    shadow: Channel,
    primary_credentials: upstream::PrimaryCredentials,
    shadow_timeout: Duration,
    report: Arc<Report>,
    /// Shadow calls still running after the client got the primary's answer.
    backlog: Arc<Backlog>,
    /// Transaction ids, shared by both APIs because they address one store.
    transactions: Correspondence,
    /// List and partition page tokens.
    page_tokens: Correspondence,
    /// Datastore query cursors.
    cursors: Correspondence,
    /// The shadow's update time or version for the primary's, per document or
    /// entity, for preconditions the client copied from a primary answer.
    update_times: Stamps,
    /// The primary's `serverTimestamp` value for the shadow's, per field, so a
    /// later read of a server-set field compares equal.
    server_times: ServerTimes,
}

impl Mirror {
    /// The primary's copy of a call: the client's metadata with this proxy's
    /// credentials for the primary set on it.
    async fn to_primary<T>(
        &self,
        metadata: &MetadataMap,
        message: T,
    ) -> Result<Request<T>, Status> {
        let mut metadata = forwarded(metadata);
        self.primary_credentials.apply(&mut metadata).await?;
        Ok(Request::from_parts(metadata, Extensions::new(), message))
    }

    /// A place in the backlog for the shadow's copy of `method`, or `None`
    /// when the backlog is full and the call goes unshadowed.
    fn admit(&self, method: &'static str) -> Option<Ticket> {
        let ticket = self.backlog.admit();
        if ticket.is_none() {
            warn!(
                method,
                "{SHADOW_BACKLOG} shadow calls are still running; not shadowing this one"
            );
            self.report.record_unshadowed(method);
        }
        ticket
    }

    /// Hold a shadow call to the configured timeout. The primary is not held to
    /// one: its latency is the client's to judge.
    async fn within_timeout<T>(
        &self,
        shadow: impl Future<Output = Result<T, Status>>,
    ) -> Result<T, Status> {
        let timeout = self.shadow_timeout;
        tokio::time::timeout(timeout, shadow)
            .await
            .unwrap_or_else(|_| {
                Err(Status::deadline_exceeded(format!(
                    "the shadow did not answer within {timeout:?}"
                )))
            })
    }

    /// Compare both answers through `view` and record the result.
    fn compare<T: ?Sized, V>(
        &self,
        method: &'static str,
        request: &dyn Debug,
        primary: Result<&T, &Status>,
        shadow: Result<&T, &Status>,
        view: impl Fn(&T) -> V,
    ) where
        V: PartialEq + Debug,
    {
        let primary = primary.map(&view);
        let shadow = shadow.map(&view);

        let agree = match (&primary, &shadow) {
            (Ok(primary), Ok(shadow)) => primary == shadow,
            (Err(primary), Err(shadow)) => primary.code() == shadow.code(),
            _ => false,
        };

        if agree {
            self.report.record_match(method);
        } else {
            self.report.record_divergence(Divergence::new(
                method,
                format!("{request:?}"),
                describe(&primary),
                describe(&shadow),
            ));
        }
    }
}

#[cfg(test)]
impl Mirror {
    /// A mirror whose upstreams are never dialled, for unit tests of what it
    /// learns from answers and restores in them. Needs a Tokio runtime.
    pub(crate) fn unconnected() -> Self {
        let nowhere = || {
            Upstream::parse("127.0.0.1:1")
                .and_then(|upstream| upstream.channel())
                .expect("a lazy channel")
        };
        Mirror {
            primary: nowhere(),
            shadow: nowhere(),
            primary_credentials: upstream::PrimaryCredentials::default(),
            shadow_timeout: DEFAULT_SHADOW_TIMEOUT,
            report: Arc::new(Report::in_memory()),
            backlog: Arc::new(Backlog::new(SHADOW_BACKLOG)),
            transactions: Correspondence::default(),
            page_tokens: Correspondence::default(),
            cursors: Correspondence::default(),
            update_times: Stamps::default(),
            server_times: ServerTimes::default(),
        }
    }
}

fn describe<V: Debug>(outcome: &Result<V, &Status>) -> String {
    match outcome {
        Ok(view) => format!("{view:?}"),
        Err(status) => format!("{:?}: {}", status.code(), status.message()),
    }
}

/// The client's metadata, minus the headers that only describe its own hop.
fn forwarded(metadata: &MetadataMap) -> MetadataMap {
    let mut metadata = metadata.clone();
    for header in HOP_HEADERS {
        metadata.remove(header);
    }
    metadata
}

/// Rebuild a request for one upstream from the client's metadata.
fn outgoing<T>(metadata: &MetadataMap, message: T) -> Request<T> {
    Request::from_parts(forwarded(metadata), Extensions::new(), message)
}

/// The shadow calls that run after the client already has the primary's answer.
///
/// A client that got an answer may act on it: write what it read, or send back
/// the transaction id or page token it was given. So each shadow call waits for
/// every shadow call that was still running when its own request arrived, and
/// only then rewrites its request, after the opaque values those calls returned
/// have been paired. Calls that overlap at the client get no order between them,
/// on the shadow as on the primary.
pub(crate) struct Backlog {
    /// One receiver per admitted call. Nothing is ever sent; the channel closes
    /// when the call's [`Ticket`] drops.
    running: Mutex<Vec<watch::Receiver<()>>>,
    slots: Arc<Semaphore>,
}

/// A shadow call's place in the [`Backlog`], held until the call is compared.
pub(crate) struct Ticket {
    _slot: OwnedSemaphorePermit,
    _done: watch::Sender<()>,
}

impl Backlog {
    fn new(capacity: usize) -> Self {
        Self {
            running: Mutex::default(),
            slots: Arc::new(Semaphore::new(capacity)),
        }
    }

    /// The calls running now, for a call that has to come after them.
    pub(crate) fn running(&self) -> Vec<watch::Receiver<()>> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        running.retain(|done| done.has_changed().is_ok());
        running.clone()
    }

    /// Register a call. It counts as running, and later calls wait for it,
    /// from now on: before the client sees the primary's answer.
    fn admit(&self) -> Option<Ticket> {
        let slot = self.slots.clone().try_acquire_owned().ok()?;
        let (done, receiver) = watch::channel(());
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(receiver);
        Some(Ticket {
            _slot: slot,
            _done: done,
        })
    }

    /// Wait until no shadow call is running.
    async fn settled(&self) {
        loop {
            let running = self.running();
            if running.is_empty() {
                return;
            }
            finished(running).await;
        }
    }
}

/// Wait for each of `calls` to finish.
pub(crate) async fn finished(calls: Vec<watch::Receiver<()>>) {
    for mut done in calls {
        // Nothing is sent, so this returns once the sender is dropped.
        let _ = done.changed().await;
    }
}

/// A server-streaming answer, read to the end so it can be compared and then
/// replayed to the client.
pub(crate) struct Collected<T> {
    metadata: MetadataMap,
    items: Vec<T>,
    /// The status the stream ended with, if it ended in an error part-way.
    error: Option<Status>,
}

impl<T> Collected<T> {
    /// The items, or the error the stream ended with. A stream that failed
    /// part-way is compared as that failure.
    fn outcome(&self) -> Result<&[T], &Status> {
        match &self.error {
            Some(status) => Err(status),
            None => Ok(&self.items),
        }
    }
}

impl<T: Clone> Collected<T> {
    /// A copy to compare in the background, without the response metadata
    /// that only the client needs.
    fn detached(&self) -> Self {
        Self {
            metadata: MetadataMap::new(),
            items: self.items.clone(),
            error: self.error.clone(),
        }
    }
}

async fn collect<T>(
    call: impl Future<Output = Result<Response<Streaming<T>>, Status>>,
) -> Result<Collected<T>, Status> {
    let (metadata, mut stream, _) = call.await?.into_parts();
    let mut items = Vec::new();
    loop {
        match stream.message().await {
            Ok(Some(item)) => items.push(item),
            Ok(None) => {
                return Ok(Collected {
                    metadata,
                    items,
                    error: None,
                })
            }
            Err(status) => {
                return Ok(Collected {
                    metadata,
                    items,
                    error: Some(status),
                })
            }
        }
    }
}

/// Server-streaming responses the proxy hands back to the client.
pub type BoxStream<T> = Pin<Box<dyn Stream<Item = Result<T, Status>> + Send + 'static>>;

/// Replay a collected primary stream to the client exactly as it arrived.
fn replay<T: Send + 'static>(
    collected: Result<Collected<T>, Status>,
) -> Result<Response<BoxStream<T>>, Status> {
    let Collected {
        metadata,
        items,
        error,
    } = collected?;
    let stream = tokio_stream::iter(items.into_iter().map(Ok).chain(error.map(Err)));
    Ok(Response::from_parts(
        metadata,
        Box::pin(stream) as BoxStream<T>,
        Extensions::new(),
    ))
}

/// A running proxy.
pub struct RunningShadow {
    /// Address actually bound. With port 0 this is the OS-assigned port.
    pub addr: SocketAddr,
    /// Everything compared so far.
    pub report: Arc<Report>,
    backlog: Arc<Backlog>,
    grpc: tokio::task::JoinHandle<Result<(), tonic::transport::Error>>,
    acceptor: tokio::task::JoinHandle<()>,
    shutdown: watch::Sender<bool>,
}

impl RunningShadow {
    /// Wait until every call made so far has been compared. A client's call
    /// returns as soon as the primary answers, so the report can lag behind it.
    pub async fn settled(&self) {
        self.backlog.settled().await;
    }

    /// Stop the proxy and wait for it to finish.
    pub async fn shutdown(self) -> Result<()> {
        // A send error means every receiver is already gone, i.e. the proxy
        // stopped on its own; nothing left to signal.
        let _ = self.shutdown.send(true);
        // The acceptor stops its HTTP/1.1 relays before it returns.
        self.acceptor
            .await
            .context("shadow acceptor task panicked")?;

        // Graceful shutdown waits for in-flight calls, and a passed-through
        // `Listen` only ends when the primary ends it. Give calls a moment to
        // finish, then stop regardless.
        let mut grpc = self.grpc;
        let stopped = match tokio::time::timeout(SHUTDOWN_GRACE, &mut grpc).await {
            Ok(finished) => finished
                .context("shadow gRPC task panicked")?
                .context("shadow proxy returned an error during shutdown"),
            Err(_) => {
                debug!("in-flight calls outlasted the shutdown grace period; aborting them");
                grpc.abort();
                Ok(())
            }
        };

        // Let the shadow calls still running be compared, so the report covers
        // what the client did.
        if tokio::time::timeout(SHUTDOWN_GRACE, self.backlog.settled())
            .await
            .is_err()
        {
            debug!("shadow calls outlasted the shutdown grace period; leaving them uncompared");
        }
        stopped
    }
}

/// Nothing to rewrite in the shadow's copy of this request.
fn as_is<T>(_: &Mirror, _: &mut T) {}

/// Nothing opaque in these answers to pair up.
fn nothing_to_learn<R, T>(_: &Mirror, _: &R, _: Result<&T, &Status>, _: Result<&T, &Status>) {}

/// Whether an opaque value is present. Its bytes are each side's own; whether
/// there is one at all is part of the contract.
fn present(opaque: &[u8]) -> bool {
    !opaque.is_empty()
}

/// The first opaque value in a stream, which is where a transaction begun by a
/// read is announced.
fn first_present<'a>(values: impl IntoIterator<Item = &'a [u8]>) -> &'a [u8] {
    values
        .into_iter()
        .find(|value| present(value))
        .unwrap_or_default()
}

/// One page of a listing, with whether the upstream said there is another.
#[derive(Debug, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub more_pages: bool,
}

/// Bind and start proxying in background tasks.
///
/// Binding happens before returning so a caller (or a test) knows the port is
/// live and can connect without polling.
pub async fn spawn(config: ShadowConfig) -> Result<RunningShadow> {
    if config.primary_token_command.is_some()
        && !config.addr.ip().is_loopback()
        && !config.allow_non_loopback
    {
        bail!(
            "refusing to bind {} with --primary-token-command: the proxy checks no credential, \
             so anything that can reach a non-loopback port acts on the primary as the token's \
             principal. Bind loopback, or pass --allow-non-loopback",
            config.addr
        );
    }

    let report = Arc::new(match &config.report_path {
        Some(path) => Report::appending_to(path)?,
        None => Report::in_memory(),
    });

    let primary = Upstream::parse(&config.primary).context("invalid --primary")?;
    let shadow = Upstream::parse(&config.shadow).context("invalid --shadow")?;
    let backlog = Arc::new(Backlog::new(SHADOW_BACKLOG));
    let mirror = Arc::new(Mirror {
        primary: primary.channel().context("invalid --primary")?,
        shadow: shadow.channel().context("invalid --shadow")?,
        primary_credentials: upstream::PrimaryCredentials::new(
            config.primary_token_command.clone(),
            config.primary_quota_project.clone(),
        )?,
        shadow_timeout: config.shadow_timeout,
        report: report.clone(),
        backlog: backlog.clone(),
        transactions: Correspondence::default(),
        page_tokens: Correspondence::default(),
        cursors: Correspondence::default(),
        update_times: Stamps::default(),
        server_times: ServerTimes::default(),
    });

    let listener = TcpListener::bind(config.addr)
        .await
        .with_context(|| format!("failed to bind {}", config.addr))?;
    let addr = listener
        .local_addr()
        .context("failed to read bound address")?;

    let (shutdown, shutdown_rx) = tokio::sync::watch::channel(false);
    let (grpc_tx, grpc_rx) = tokio::sync::mpsc::channel::<Result<TcpStream, std::io::Error>>(32);

    let grpc = {
        let firestore = FirestoreServer::new(FirestoreShadow::new(mirror.clone()))
            .max_decoding_message_size(MAX_MESSAGE_SIZE)
            .max_encoding_message_size(MAX_MESSAGE_SIZE);
        let datastore = DatastoreServer::new(DatastoreShadow::new(mirror))
            .max_decoding_message_size(MAX_MESSAGE_SIZE)
            .max_encoding_message_size(MAX_MESSAGE_SIZE);
        let mut shutdown_rx = shutdown_rx.clone();
        tokio::spawn(async move {
            tonic::transport::Server::builder()
                .add_service(firestore)
                .add_service(datastore)
                .serve_with_incoming_shutdown(
                    tokio_stream::wrappers::ReceiverStream::new(grpc_rx),
                    async move {
                        let _ = shutdown_rx.wait_for(|stopped| *stopped).await;
                    },
                )
                .await
        })
    };

    let acceptor = {
        let relay_to: Option<Arc<str>> = primary.relay_target().map(Arc::from);
        let mut shutdown_rx = shutdown_rx;
        tokio::spawn(async move {
            // Kept so that shutdown can stop them: an HTTP/1.1 relay otherwise
            // keeps forwarding to the primary for as long as the client keeps
            // its connection open.
            let mut connections = JoinSet::new();
            loop {
                let accepted = tokio::select! {
                    accepted = listener.accept() => accepted,
                    Some(_) = connections.join_next(), if !connections.is_empty() => continue,
                    _ = shutdown_rx.wait_for(|stopped| *stopped) => break,
                };
                match accepted {
                    Ok((stream, peer)) => {
                        let grpc_tx = grpc_tx.clone();
                        let relay_to = relay_to.clone();
                        connections.spawn(async move {
                            dispatch_connection(stream, peer, grpc_tx, relay_to.as_deref()).await;
                        });
                    }
                    Err(error) => warn!(%error, "failed to accept a connection"),
                }
            }
            // gRPC connections were handed to the server already; what is left
            // is relays and connections not yet sorted.
            connections.shutdown().await;
            debug!("shadow acceptor stopped");
        })
    };

    Ok(RunningShadow {
        addr,
        report,
        backlog,
        grpc,
        acceptor,
        shutdown,
    })
}

/// Send gRPC connections to the mirroring server and relay anything else to
/// a plaintext primary untouched. With a TLS primary there is nowhere to relay
/// to, so anything else is closed.
async fn dispatch_connection(
    stream: TcpStream,
    peer: SocketAddr,
    grpc_tx: tokio::sync::mpsc::Sender<Result<TcpStream, std::io::Error>>,
    relay_to: Option<&str>,
) {
    match crate::local::peek_is_http2(&stream).await {
        Some(true) => {
            if grpc_tx.send(Ok(stream)).await.is_err() {
                debug!(%peer, "shadow gRPC server is gone; dropping connection");
            }
        }
        Some(false) => match relay_to {
            Some(primary) => {
                debug!(%peer, "relaying an HTTP/1.1 connection to the primary unshadowed");
                if let Err(error) = relay(stream, primary).await {
                    debug!(%peer, %error, "HTTP/1.1 relay to the primary ended");
                }
            }
            None => {
                warn!(%peer, "closing an HTTP/1.1 connection: a TLS primary cannot be relayed to")
            }
        },
        None => debug!(%peer, "connection closed before sending anything"),
    }
}

async fn relay(mut client: TcpStream, primary: &str) -> std::io::Result<()> {
    let mut upstream = TcpStream::connect(primary).await?;
    tokio::io::copy_bidirectional(&mut client, &mut upstream).await?;
    Ok(())
}

/// Run the proxy until the process is interrupted (Ctrl-C), then log a summary.
pub async fn serve(config: ShadowConfig) -> Result<()> {
    let report_path = config.report_path.clone();
    let primary_is_tls = Upstream::parse(&config.primary).is_ok_and(|primary| primary.is_tls());
    let proxy = spawn(config.clone()).await?;

    info!("fireup shadow listening on {}", proxy.addr);
    info!(
        "primary {} answers the client; shadow {} is compared against it",
        config.primary, config.shadow
    );
    info!(
        "point an SDK at the proxy with: export FIRESTORE_EMULATOR_HOST={addr} DATASTORE_EMULATOR_HOST={addr}",
        addr = proxy.addr
    );
    if primary_is_tls && config.primary_token_command.is_none() {
        warn!(
            "the primary is dialled over TLS but no --primary-token-command is set: it gets \
             the client's authorization, which an SDK in emulator mode does not fill with a \
             real credential"
        );
    }
    if let Some(path) = &report_path {
        info!("divergences are appended to {}", path.display());
    }

    tokio::signal::ctrl_c()
        .await
        .context("failed to listen for shutdown signal")?;

    info!("shutting down fireup shadow");
    let report = proxy.report.clone();
    let stopped = proxy.shutdown().await;
    let summary = report.summary();
    info!(
        matched = summary.matched,
        diverged = summary.diverged,
        unshadowed = summary.unshadowed,
        "fireup shadow stopped"
    );
    stopped
}
