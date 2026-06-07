use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use sonar_common::query::{AreaQuery, SonarQuery};
use sonar_common::{Area, AreaId, OriginId, Sonar, SonarId, SonarState};

use crate::db::Database;
use crate::error::Result;
use crate::upstream::{Snapshot, Upstream};

/// A node in the discovered ancestry graph: an origin and the origins it
/// mirrors directly. Carrying the parent set (not just the id) makes discovery
/// a path-vector protocol — a server detects a cycle by finding its own origin
/// reachable through an upstream (see docs/llm/origin-discovery.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Origin { pub id: OriginId, pub upstreams: Vec<OriginId> }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum SonarEdit {
    Title(String),
    Description(String),
    ShowOn(Option<Timestamp>),
    DoOn(Option<Timestamp>),
    DueOn(Option<Timestamp>),
    Parent(Option<SonarId>),
    Area(AreaId),
    State(SonarState),
    Relate(SonarId),
    Unrelate(SonarId),
    /// Sonar is blocked by this sonar
    Block(SonarId),
    /// Sonar is no longer blocked by this sonar
    Unblock(SonarId)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum AreaEdit {
    Name(String),
    Parent(Option<AreaId>)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Edit {
    Sonar(SonarId, SonarEdit),
    Area(AreaId, AreaEdit)
}

/// The resource produced by applying an `Edit`. Edits routed to an upstream
/// return the edited resource so it can be pushed into the local DB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum EditOutcome {
    Sonar(Sonar),
    Area(Area),
}

/// Fields needed to mint a new sonar. The id (and its origin) is assigned by
/// `Core`; the initial state is `Open(Inactive)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewSonar {
    pub area: AreaId,
    pub parent: Option<SonarId>,
    pub title: String,
    pub description: String,
    pub show_on: Option<Timestamp>,
    pub do_on: Option<Timestamp>,
    pub due_on: Option<Timestamp>,
}

/// Fields needed to mint a new area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NewArea {
    pub parent: Option<AreaId>,
    pub name: String,
}

// Handles:
// - routing edits either to DB or correct upstream
// - routing reads to DB
// - refreshing upstreams, dedupping, and pushing into DB
pub(crate) struct Core {
    /// This server's own origin. Resources with this origin are owned locally;
    /// everything else is mirrored from an upstream.
    origin: OriginId,
    db: Database,
    upstreams: Vec<Upstream>,
}

impl Core {
    pub(crate) fn new(origin: OriginId, db: Database, upstreams: Vec<Upstream>) -> Self {
        todo!()
    }

    pub(crate) async fn create_sonar(&self, draft: NewSonar) -> Result<Sonar> {
        todo!()
    }

    /// Apply an edit to a sonar (title/description/dates/reparent/state/
    /// block/relate) and return the updated sonar.
    pub(crate) async fn edit_sonar(&self, id: SonarId, edit: SonarEdit) -> Result<Sonar> {
        todo!()
    }

    pub(crate) async fn get_sonar(&self, id: &SonarId) -> Result<Sonar> {
        todo!()
    }

    pub(crate) async fn query_sonars(&self, query: &SonarQuery) -> Result<Vec<Sonar>> {
        todo!()
    }

    pub(crate) async fn create_area(&self, draft: NewArea) -> Result<Area> {
        todo!()
    }

    pub(crate) async fn edit_area(&self, id: AreaId, edit: AreaEdit) -> Result<Area> {
        todo!()
    }

    pub(crate) async fn get_area(&self, id: &AreaId) -> Result<Area> {
        todo!()
    }

    pub(crate) async fn query_areas(&self, query: &AreaQuery) -> Result<Vec<Area>> {
        todo!()
    }

    /// Run origin discovery across all upstreams (periodic tick, or on bad cache case see
    /// origin-discovery.md )
    pub(crate) async fn discover(&self, cached: bool) -> Result<Vec<Origin>> {
        todo!()
    }

    /// Pull a fresh copy of one upstream, dedup against the DB, and reconcile.
    pub(crate) async fn refresh(&self, origin: &OriginId) -> Result<()> {
        todo!()
    }

    /// Refresh every upstream (periodic tick, or when one is marked dirty).
    pub(crate) async fn refresh_all(&self) -> Result<()> {
        todo!()
    }

    /// Route an edit to the local DB or the owning upstream. Upstream edits
    /// return the edited resource, (already reflected into the DB).
    async fn apply(&self, edit: Edit) -> Result<EditOutcome> {
        todo!()
    }

    // ----- Upstream-facing service surface -----
    // The in-process equivalent of the `UpstreamServer` HTTP endpoints. Both
    // `HttpTransport` (via HTTP handlers) and `CoreTransport` call these on the
    // *remote* core when servicing a downstream's request. `discover` (above)
    // is the third member of this surface.

    /// Produce a snapshot of this server's resources changed since `since`, for
    /// a downstream's refresh.
    pub(crate) async fn serve_snapshot(&self, since: Timestamp) -> Result<Snapshot> {
        todo!()
    }

    /// Service an edit forwarded from a downstream: apply it (routing locally or
    /// onward) and return the edited resource.
    pub(crate) async fn serve_forward(&self, edit: &Edit) -> Result<EditOutcome> {
        todo!()
    }

    /// Wire up an additional upstream after construction. Test-only: production
    /// upstreams are fixed at `new`; tests use this to build cyclic/diamond
    /// topologies that can't be constructed in dependency order.
    #[cfg(test)]
    pub(crate) fn add_upstream(&mut self, upstream: Upstream) {
        self.upstreams.push(upstream);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sonar_common::query::{Query, RelMatch, SonarPredicate, StrMatch};
    use sonar_common::{AreaId, Sonar, SonarClosedSubstate, SonarOpenSubstate, SonarState};

    use crate::error::Error;
    use crate::testutil::*;

    use super::{AreaEdit, Core, NewArea, NewSonar, SonarEdit};

    /// A standalone core (no upstreams) owning origin `home`.
    fn core() -> Core {
        Core::new(oid("home"), mem_db(), Vec::new())
    }

    async fn area(c: &Core, name: &str) -> AreaId {
        c.create_area(NewArea { parent: None, name: name.into() }).await.unwrap().id().clone()
    }

    async fn sonar(c: &Core, area: &AreaId, title: &str) -> Sonar {
        c.create_sonar(NewSonar {
            area: area.clone(),
            parent: None,
            title: title.into(),
            description: String::new(),
            show_on: None,
            do_on: None,
            due_on: None,
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn create_sonar_assigns_local_origin_and_default_state() {
        let c = core();
        let a = area(&c, "inbox").await;
        let s = sonar(&c, &a, "task").await;
        assert_eq!(s.id().origin, oid("home"), "minted with this server's origin");
        assert_eq!(s.title(), "task");
        assert_eq!(s.state(), &SonarState::Open(SonarOpenSubstate::Inactive));
        assert_eq!(c.get_sonar(s.id()).await.unwrap(), s);
    }

    #[tokio::test]
    async fn get_missing_sonar_is_not_found() {
        let c = core();
        assert!(matches!(c.get_sonar(&sid("home", 1)).await, Err(Error::SonarNotFound(_))));
    }

    #[tokio::test]
    async fn edit_sonar_updates_field_and_bumps_updated_on() {
        let c = core();
        let a = area(&c, "inbox").await;
        let s = sonar(&c, &a, "old").await;
        let edited = c.edit_sonar(s.id().clone(), SonarEdit::Title("new".into())).await.unwrap();
        assert_eq!(edited.title(), "new");
        assert!(edited.updated_on() >= s.updated_on());
    }

    #[tokio::test]
    async fn state_transition_is_recorded_in_history() {
        let c = core();
        let a = area(&c, "inbox").await;
        let s = sonar(&c, &a, "task").await;
        let done = SonarState::Closed(SonarClosedSubstate::Complete);
        let edited = c.edit_sonar(s.id().clone(), SonarEdit::State(done.clone())).await.unwrap();
        assert_eq!(edited.state(), &done);
        assert!(!edited.history().is_empty(), "state changes append history");
    }

    #[tokio::test]
    async fn rejects_out_of_order_dates() {
        // NOTES.md: show <= do <= due.
        let c = core();
        let a = area(&c, "inbox").await;
        let s = sonar(&c, &a, "task").await;
        c.edit_sonar(s.id().clone(), SonarEdit::ShowOn(Some(ts(300)))).await.unwrap();
        let res = c.edit_sonar(s.id().clone(), SonarEdit::DueOn(Some(ts(100)))).await;
        assert!(matches!(res, Err(Error::Invalid(_))));
    }

    #[tokio::test]
    async fn create_and_edit_area() {
        let c = core();
        let a = c.create_area(NewArea { parent: None, name: "home".into() }).await.unwrap();
        assert_eq!(a.id().origin, oid("home"));
        let renamed =
            c.edit_area(a.id().clone(), AreaEdit::Name("house".into())).await.unwrap();
        assert_eq!(renamed.name(), "house");
        assert_eq!(c.get_area(a.id()).await.unwrap(), renamed);
    }

    #[tokio::test]
    async fn query_sonars_filters() {
        let c = core();
        let a = area(&c, "inbox").await;
        let milk = sonar(&c, &a, "buy milk").await;
        let _eggs = sonar(&c, &a, "buy eggs").await;
        let _call = sonar(&c, &a, "call mom").await;

        let starts = Query::Predicate(SonarPredicate::Title(StrMatch::StartsWith("buy".into())));
        assert_eq!(c.query_sonars(&starts).await.unwrap().len(), 2);

        let exact = Query::Predicate(SonarPredicate::Title(StrMatch::Eq("buy milk".into())));
        assert_eq!(
            id_set(&c.query_sonars(&exact).await.unwrap()),
            HashSet::from([milk.id().clone()])
        );
    }

    #[tokio::test]
    async fn block_edit_is_queryable() {
        let c = core();
        let a = area(&c, "inbox").await;
        let x = sonar(&c, &a, "x").await;
        let y = sonar(&c, &a, "y").await;
        // x is blocked by y.
        c.edit_sonar(x.id().clone(), SonarEdit::Block(y.id().clone())).await.unwrap();
        let blocked = c
            .query_sonars(&Query::Predicate(SonarPredicate::Rel(RelMatch::IsBlocked)))
            .await
            .unwrap();
        assert_eq!(id_set(&blocked), HashSet::from([x.id().clone()]));
    }
}
