use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use sonar_common::{Area, OriginId, Sonar, SonarId};

use crate::core::{Edit, EditOutcome};
use crate::error::Result;
use crate::transport::Transport;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Blocker { pub blocker: SonarId, pub blocked: SonarId, pub created_on: Timestamp }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Related { pub a: SonarId, pub b: SonarId, pub created_on: Timestamp }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    /// Oldest edit in the snapshot, might be later than requested but never earlier
    pub since: Timestamp,

    pub sonars: Vec<Sonar>,
    pub areas: Vec<Area>,

    // For edges, created_on is used for dirty tracking bc they cannot be edited
    pub blockers: Vec<Blocker>,
    pub relations: Vec<Related>
}

/// A node in the discovered ancestry graph: an origin and the origins it
/// mirrors directly. Carrying the parent set (not just the id) makes discovery
/// a path-vector protocol — a server detects a cycle by finding its own origin
/// reachable through an upstream (see docs/llm/origin-discovery.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Origin { pub id: OriginId, pub upstreams: Vec<OriginId> }

/// A server's handle on one upstream. Owns the connection-level bookkeeping —
/// dirty flag, last-refresh time, a configurable TTL, and the cached discovery
/// table — over a pluggable `Transport` (HTTP in production, in-process for
/// tests). Swapping the transport is the seam that lets us test this struct and
/// `Core` without real HTTP.
pub(crate) struct Upstream {
    origin: OriginId,
    /// How long the snapshot/discovery caches stay fresh before a refresh is
    /// due. Configurable so tests can drive convergence with tiny values.
    ttl: Duration,
    transport: Box<dyn Transport>,
    /// Origins reachable upward through this upstream (the discovery cache).
    routes: Mutex<Vec<Origin>>,
    dirty: AtomicBool,
    last_refresh: Mutex<Option<Timestamp>>,
}

impl Upstream {
    pub(crate) fn new(origin: OriginId, ttl: Duration, transport: Box<dyn Transport>) -> Self {
        Self {
            origin,
            ttl,
            transport,
            routes: Mutex::new(Vec::new()),
            dirty: AtomicBool::new(false),
            last_refresh: Mutex::new(None),
        }
    }

    pub(crate) fn origin(&self) -> &OriginId {
        todo!()
    }

    pub(crate) fn ttl(&self) -> Duration {
        todo!()
    }

    pub(crate) fn is_dirty(&self) -> bool {
        todo!()
    }

    pub(crate) fn mark_dirty(&self) {
        todo!()
    }

    pub(crate) fn mark_clean(&self) {
        todo!()
    }

    pub(crate) fn last_refresh(&self) -> Option<Timestamp> {
        todo!()
    }

    /// Is `origin` reachable through this upstream, per the cached discovery
    /// table? A sync read of the cache — no I/O.
    pub(crate) fn is_routable(&self, origin: &OriginId) -> bool {
        todo!()
    }

    /// Pull the set of upstream resources changed since `since`.
    pub(crate) async fn snapshot(&self, since: Timestamp) -> Result<Snapshot> {
        todo!()
    }

    /// Forward a modification to the upstream and return the edited resource.
    /// Marks the upstream dirty so the next tick refreshes it.
    pub(crate) async fn forward(&self, edit: &Edit) -> Result<EditOutcome> {
        todo!()
    }

    /// Refresh the cached discovery table from this upstream. `cached == false`
    /// triggers the deep synchronous pull (see docs/llm/origin-discovery.md).
    pub(crate) async fn discover(&self, cached: bool) -> Result<Vec<Origin>> {
        todo!()
    }
}
