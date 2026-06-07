//! The wire surface between a server and one of its upstreams.
//!
//! Everything that would cross the network lives behind the `Transport` trait;
//! `Upstream` layers dirty-tracking, TTL, and the cached discovery table on top.
//! Swapping the transport is the seam that lets us test `Upstream` and `Core`
//! without real HTTP:
//!
//! - [`HttpTransport`] — production; real requests to a remote `UpstreamServer`.
//! - [`StubTransport`] — canned responses for testing one `Upstream` in
//!   isolation.
//! - [`CoreTransport`] — short-circuits the HTTP loopback straight into an
//!   in-process `Core`, so a whole DAG of servers can be wired up in one
//!   process. All "real algorithm" topology tests use this.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use jiff::Timestamp;
use tokio::sync::Mutex as AsyncMutex;

use crate::core::{Core, Edit, EditOutcome};
use crate::error::Result;
use crate::upstream::{Origin, Snapshot};

#[async_trait]
pub(crate) trait Transport: Send + Sync {
    /// Pull the upstream's resources changed since `since`.
    async fn snapshot(&self, since: Timestamp) -> Result<Snapshot>;

    /// Forward an edit to the upstream and return the edited resource.
    async fn forward(&self, edit: &Edit) -> Result<EditOutcome>;

    /// Fetch the upstream's discovered ancestry set (including itself).
    /// `cached == true` returns the upstream's cached set; `cached == false`
    /// asks it to reassemble by recursing through its own upstreams.
    async fn discover(&self, cached: bool) -> Result<Vec<Origin>>;
}

// ---------------------------------------------------------------------------
// HttpTransport — production
// ---------------------------------------------------------------------------

/// Real HTTP requests to the upstream's `UpstreamServer`.
pub(crate) struct HttpTransport {
    client: reqwest::Client,
    base_url: String,
}

impl HttpTransport {
    pub(crate) fn new(base_url: String) -> Self {
        Self { client: reqwest::Client::new(), base_url }
    }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn snapshot(&self, since: Timestamp) -> Result<Snapshot> {
        todo!()
    }

    async fn forward(&self, edit: &Edit) -> Result<EditOutcome> {
        todo!()
    }

    async fn discover(&self, cached: bool) -> Result<Vec<Origin>> {
        todo!()
    }
}

// ---------------------------------------------------------------------------
// StubTransport — single-Upstream unit tests
// ---------------------------------------------------------------------------

/// Canned transport for exercising a single `Upstream` in isolation. Holds the
/// response each method returns and records forwarded edits so tests can assert
/// on the `Upstream`'s own bookkeeping (dirty flag, caching, TTL). Methods
/// should honor `up` to simulate a dead link.
pub(crate) struct StubTransport {
    pub snapshot: Mutex<Snapshot>,
    pub origins: Mutex<Vec<Origin>>,
    pub forwarded: Mutex<Vec<Edit>>,
    pub forward_result: Box<dyn Fn(&Edit) -> Result<EditOutcome> + Send + Sync>,
    /// When false, every call should fail (a dead link).
    pub up: AtomicBool,
}

impl StubTransport {
    pub(crate) fn new(
        snapshot: Snapshot,
        origins: Vec<Origin>,
        forward_result: impl Fn(&Edit) -> Result<EditOutcome> + Send + Sync + 'static,
    ) -> Self {
        Self {
            snapshot: Mutex::new(snapshot),
            origins: Mutex::new(origins),
            forwarded: Mutex::new(Vec::new()),
            forward_result: Box::new(forward_result),
            up: AtomicBool::new(true),
        }
    }

    /// Cut or restore the simulated link.
    pub(crate) fn set_connected(&self, connected: bool) {
        self.up.store(connected, Ordering::SeqCst);
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.up.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Transport for StubTransport {
    async fn snapshot(&self, since: Timestamp) -> Result<Snapshot> {
        todo!()
    }

    async fn forward(&self, edit: &Edit) -> Result<EditOutcome> {
        todo!()
    }

    async fn discover(&self, cached: bool) -> Result<Vec<Origin>> {
        todo!()
    }
}

// ---------------------------------------------------------------------------
// CoreTransport — in-process topology tests
// ---------------------------------------------------------------------------

/// Short-circuits the HTTP loopback: instead of making a request to a remote
/// server, it calls straight into an in-process `Core` standing in for that
/// server. Wiring each `Upstream`'s transport to a peer `Core` builds an entire
/// DAG in one process, so the real discovery / edit-propagation algorithms can
/// be tested without sockets. The link can be cut to simulate a broken
/// connection; methods should honor `up` and otherwise delegate to the remote
/// `Core`'s upstream-facing service methods.
#[derive(Clone)]
pub(crate) struct CoreTransport {
    remote: Arc<AsyncMutex<Core>>,
    up: Arc<AtomicBool>,
}

impl CoreTransport {
    pub(crate) fn new(remote: Arc<AsyncMutex<Core>>) -> Self {
        Self { remote, up: Arc::new(AtomicBool::new(true)) }
    }

    /// Cut (`false`) or restore (`true`) the simulated link.
    pub(crate) fn set_connected(&self, connected: bool) {
        self.up.store(connected, Ordering::SeqCst);
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.up.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Transport for CoreTransport {
    async fn snapshot(&self, since: Timestamp) -> Result<Snapshot> {
        todo!()
    }

    async fn forward(&self, edit: &Edit) -> Result<EditOutcome> {
        todo!()
    }

    async fn discover(&self, cached: bool) -> Result<Vec<Origin>> {
        todo!()
    }
}
