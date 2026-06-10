use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use sonar_common::{Area, OriginId, Sonar, SonarId};

use crate::core::{Edit, EditOutcome, Origin};
use crate::error::Result;
use crate::transport::Transport;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Blocker {
    pub blocker: SonarId,
    pub blocked: SonarId,
    pub created_on: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Related {
    pub a: SonarId,
    pub b: SonarId,
    pub created_on: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    /// Oldest edit in the snapshot, might be later than requested but never earlier
    pub since: Timestamp,

    pub sonars: Vec<Sonar>,
    pub areas: Vec<Area>,

    // For edges, created_on is used for dirty tracking bc they cannot be edited
    pub blockers: Vec<Blocker>,
    pub relations: Vec<Related>,
}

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
        &self.origin
    }

    pub(crate) fn ttl(&self) -> Duration {
        self.ttl
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    pub(crate) fn mark_clean(&self) {
        self.dirty.store(false, Ordering::SeqCst);
    }

    pub(crate) fn last_refresh(&self) -> Option<Timestamp> {
        *self.last_refresh.lock().unwrap()
    }

    /// Is `origin` reachable through this upstream, per the cached discovery
    /// table? A sync read of the cache — no I/O.
    pub(crate) fn is_routable(&self, origin: &OriginId) -> bool {
        self.routes.lock().unwrap().iter().any(|o| &o.id == origin)
    }

    /// Pull the set of upstream resources changed since `since`.
    pub(crate) async fn snapshot(&self, since: Timestamp) -> Result<Snapshot> {
        let snapshot = self.transport.snapshot(since).await?;
        *self.last_refresh.lock().unwrap() = Some(Timestamp::now());
        Ok(snapshot)
    }

    /// Forward a modification to the upstream and return the edited resource.
    /// Marks the upstream dirty so the next tick refreshes it.
    pub(crate) async fn forward(&self, edit: &Edit) -> Result<EditOutcome> {
        let outcome = self.transport.forward(edit).await?;
        self.mark_dirty();
        Ok(outcome)
    }

    /// Refresh the cached discovery table from this upstream. `cached == false`
    /// triggers the deep synchronous pull (see docs/llm/origin-discovery.md).
    pub(crate) async fn discover(&self, cached: bool) -> Result<Vec<Origin>> {
        let origins = self.transport.discover(cached).await?;
        *self.routes.lock().unwrap() = origins.clone();
        Ok(origins)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use crate::core::{Edit, EditOutcome, Origin, SonarEdit};
    use crate::error::Error;
    use crate::testutil::*;
    use crate::transport::StubTransport;

    use super::Upstream;

    /// A connected stub whose `forward` always succeeds with a dummy sonar.
    fn stub() -> Arc<StubTransport> {
        Arc::new(StubTransport::new(empty_snapshot(), Vec::new(), |_edit| {
            Ok(EditOutcome::Sonar(
                SonarBuilder::new(sid("o", 1), aid("o", 1)).build(),
            ))
        }))
    }

    fn upstream_with(origin: &str, transport: Arc<StubTransport>) -> Upstream {
        Upstream::new(oid(origin), Duration::from_millis(5), Box::new(transport))
    }

    #[test]
    fn exposes_origin_and_ttl() {
        let up = upstream_with("root", stub());
        assert_eq!(up.origin(), &oid("root"));
        assert_eq!(up.ttl(), Duration::from_millis(5));
    }

    #[test]
    fn dirty_flag_round_trips() {
        let up = upstream_with("root", stub());
        assert!(!up.is_dirty());
        up.mark_dirty();
        assert!(up.is_dirty());
        up.mark_clean();
        assert!(!up.is_dirty());
    }

    #[tokio::test]
    async fn forward_records_marks_dirty_and_returns_outcome() {
        let t = stub();
        let up = upstream_with("root", t.clone());
        let edit = Edit::Sonar(sid("o", 1), SonarEdit::Title("x".into()));

        let out = up.forward(&edit).await.unwrap();
        assert!(matches!(out, EditOutcome::Sonar(_)));
        assert!(up.is_dirty(), "a forwarded edit marks the upstream dirty");
        assert_eq!(
            t.forwarded.lock().unwrap().len(),
            1,
            "the edit reached the transport"
        );
    }

    #[tokio::test]
    async fn snapshot_updates_last_refresh() {
        let up = upstream_with("root", stub());
        assert!(up.last_refresh().is_none());
        up.snapshot(ts(0)).await.unwrap();
        assert!(up.last_refresh().is_some());
    }

    #[tokio::test]
    async fn discover_populates_routing_table() {
        let origins = vec![
            Origin {
                id: oid("root"),
                upstreams: Vec::new(),
            },
            Origin {
                id: oid("mid"),
                upstreams: vec![oid("root")],
            },
        ];
        let t = Arc::new(StubTransport::new(
            empty_snapshot(),
            origins.clone(),
            |_e| {
                Ok(EditOutcome::Sonar(
                    SonarBuilder::new(sid("o", 1), aid("o", 1)).build(),
                ))
            },
        ));
        let up = upstream_with("mid", t);

        assert!(
            !up.is_routable(&oid("root")),
            "nothing routable before discovery"
        );
        let got = up.discover(true).await.unwrap();
        assert_eq!(got, origins);
        assert!(up.is_routable(&oid("root")));
        assert!(up.is_routable(&oid("mid")));
        assert!(!up.is_routable(&oid("leaf")));
    }

    #[tokio::test]
    async fn calls_fail_when_link_is_down() {
        let t = stub();
        let up = upstream_with("root", t.clone());

        // Healthy.
        up.snapshot(ts(0)).await.unwrap();

        // Cut the link: every call surfaces a transport error.
        t.set_connected(false);
        assert!(matches!(up.snapshot(ts(0)).await, Err(Error::Transport(_))));
        let edit = Edit::Sonar(sid("o", 1), SonarEdit::Title("x".into()));
        assert!(matches!(up.forward(&edit).await, Err(Error::Transport(_))));
        assert!(matches!(up.discover(true).await, Err(Error::Transport(_))));

        // Restore.
        t.set_connected(true);
        up.snapshot(ts(0)).await.unwrap();
    }
}
