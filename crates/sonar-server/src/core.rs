use std::sync::Mutex;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use sonar_common::query::{AreaQuery, Query, SonarQuery};
use sonar_common::{
    Area, AreaId, OriginId, Sonar, SonarHistory, SonarId, SonarOpenSubstate, SonarState,
};

use crate::db::Database;
use crate::error::{Error, Result};
use crate::upstream::{Snapshot, Upstream};

const ID_ALLOC_ATTEMPTS: usize = 16;

/// A node in the discovered ancestry graph: an origin and the origins it
/// mirrors directly. Carrying the parent set (not just the id) makes discovery
/// a path-vector protocol — a server detects a cycle by finding its own origin
/// reachable through an upstream (see docs/llm/origin-discovery.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Origin {
    pub id: OriginId,
    pub upstreams: Vec<OriginId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct UpstreamStatus {
    pub origin: OriginId,
    pub dirty: bool,
    pub last_refresh: Option<Timestamp>,
    pub ttl_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SyncStatus {
    pub origin: OriginId,
    pub published: Vec<Origin>,
    pub upstreams: Vec<UpstreamStatus>,
}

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
    Unblock(SonarId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum AreaEdit {
    Name(String),
    Parent(Option<AreaId>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Edit {
    Sonar(SonarId, SonarEdit),
    Area(AreaId, AreaEdit),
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
    /// This server's published reachability set (self ∪ ancestors), refreshed
    /// by `discover` and served one-hop to descendants via `serve_discover`.
    published: Mutex<Vec<Origin>>,
}

fn edit_owner(edit: &Edit) -> &OriginId {
    match edit {
        Edit::Sonar(id, _) => &id.origin,
        Edit::Area(id, _) => &id.origin,
    }
}

/// show ≤ do ≤ due, considering only the dates that are set.
fn check_dates(
    show: Option<Timestamp>,
    doo: Option<Timestamp>,
    due: Option<Timestamp>,
) -> Result<()> {
    let seq: Vec<Timestamp> = [show, doo, due].into_iter().flatten().collect();
    if seq.windows(2).any(|w| w[0] > w[1]) {
        return Err(Error::Invalid(
            "show/do/due must be in increasing order".into(),
        ));
    }
    Ok(())
}

/// A timestamp strictly greater than `prev`, so the monotonic DB guard accepts
/// the write even when the wall clock didn't visibly advance.
fn bumped(prev: Timestamp) -> Timestamp {
    let now = Timestamp::now();
    if now > prev {
        now
    } else {
        prev.checked_add(SignedDuration::from_nanos(1))
            .unwrap_or(prev)
    }
}

impl Core {
    pub(crate) fn new(origin: OriginId, db: Database, upstreams: Vec<Upstream>) -> Self {
        Self {
            origin,
            db,
            upstreams,
            published: Mutex::new(Vec::new()),
        }
    }

    pub(crate) async fn create_sonar(&self, draft: NewSonar) -> Result<Sonar> {
        check_dates(draft.show_on, draft.do_on, draft.due_on)?;
        let id = self.mint_sonar_id().await?;
        let now = Timestamp::now();
        let sonar = Sonar::new(
            id,
            draft.area,
            draft.parent,
            draft.title,
            draft.description,
            now,
            now,
            draft.show_on,
            draft.do_on,
            draft.due_on,
            SonarState::Open(SonarOpenSubstate::Inactive),
            Vec::new(),
        );
        self.db.put_sonar(sonar.clone()).await?;
        Ok(sonar)
    }

    /// Apply an edit to a sonar (title/description/dates/reparent/state/
    /// block/relate) and return the updated sonar.
    pub(crate) async fn edit_sonar(&self, id: SonarId, edit: SonarEdit) -> Result<Sonar> {
        match self.apply(Edit::Sonar(id, edit)).await? {
            EditOutcome::Sonar(s) => Ok(s),
            EditOutcome::Area(_) => unreachable!("a sonar edit produced an area"),
        }
    }

    pub(crate) async fn get_sonar(&self, id: &SonarId) -> Result<Sonar> {
        self.db.get_sonar(id).await
    }

    pub(crate) async fn query_sonars(&self, query: &SonarQuery) -> Result<Vec<Sonar>> {
        self.db.query_sonars(query).await
    }

    pub(crate) async fn create_area(&self, draft: NewArea) -> Result<Area> {
        let id = self.mint_area_id().await?;
        let now = Timestamp::now();
        let area = Area::new(id, draft.parent, draft.name, now, now, None);
        self.db.put_area(area.clone()).await?;
        Ok(area)
    }

    pub(crate) async fn edit_area(&self, id: AreaId, edit: AreaEdit) -> Result<Area> {
        match self.apply(Edit::Area(id, edit)).await? {
            EditOutcome::Area(a) => Ok(a),
            EditOutcome::Sonar(_) => unreachable!("an area edit produced a sonar"),
        }
    }

    pub(crate) async fn get_area(&self, id: &AreaId) -> Result<Area> {
        self.db.get_area(id).await
    }

    pub(crate) async fn query_areas(&self, query: &AreaQuery) -> Result<Vec<Area>> {
        self.db.query_areas(query).await
    }

    pub(crate) async fn healthcheck_storage(&self) -> Result<()> {
        self.db.healthcheck().await
    }

    pub(crate) fn sync_status(&self) -> SyncStatus {
        SyncStatus {
            origin: self.origin.clone(),
            published: self.published.lock().unwrap().clone(),
            upstreams: self
                .upstreams
                .iter()
                .map(|up| UpstreamStatus {
                    origin: up.origin().clone(),
                    dirty: up.is_dirty(),
                    last_refresh: up.last_refresh(),
                    ttl_seconds: up.ttl().as_secs(),
                })
                .collect(),
        }
    }

    /// Run origin discovery across all upstreams (periodic tick, or on bad cache case see
    /// origin-discovery.md ). Assembles `{self} ∪ ⋃ upstream published sets`,
    /// detecting a cycle when this origin is reachable through one of its own
    /// upstreams.
    pub(crate) async fn discover(&self, cached: bool) -> Result<Vec<Origin>> {
        let mut set: Vec<Origin> = vec![Origin {
            id: self.origin.clone(),
            upstreams: self.upstreams.iter().map(|u| u.origin().clone()).collect(),
        }];
        for up in &self.upstreams {
            let remote = up.discover(cached).await?;
            if remote.iter().any(|o| o.id == self.origin) {
                return Err(Error::Invalid(format!(
                    "discovery cycle: origin {} reachable through its own upstream",
                    self.origin.as_str()
                )));
            }
            for o in remote {
                if !set.iter().any(|e| e.id == o.id) {
                    set.push(o);
                }
            }
        }
        *self.published.lock().unwrap() = set.clone();
        Ok(set)
    }

    /// Pull a fresh copy of one upstream, dedup against the DB, and reconcile.
    pub(crate) async fn refresh(&self, origin: &OriginId) -> Result<()> {
        let up = self
            .upstreams
            .iter()
            .find(|u| u.origin() == origin)
            .ok_or_else(|| Error::UnknownUpstream(origin.clone()))?;
        let since = up
            .last_refresh()
            .unwrap_or_else(|| Timestamp::from_second(0).unwrap());
        let snap = up.snapshot(since).await?;
        for area in snap.areas {
            self.db.put_area(area).await?;
        }
        for sonar in snap.sonars {
            self.db.put_sonar(sonar).await?;
        }
        for b in snap.blockers {
            self.db.block(&b.blocked, &b.blocker).await?;
        }
        for r in snap.relations {
            self.db.relate(&r.a, &r.b).await?;
        }
        up.mark_clean();
        Ok(())
    }

    /// Refresh every upstream (periodic tick, or when one is marked dirty).
    pub(crate) async fn refresh_all(&self) -> Result<()> {
        for up in &self.upstreams {
            self.refresh(up.origin()).await?;
        }
        Ok(())
    }

    /// Route an edit to the local DB or the owning upstream. Upstream edits
    /// return the edited resource, (already reflected into the DB).
    async fn apply(&self, edit: Edit) -> Result<EditOutcome> {
        if edit_owner(&edit) == &self.origin {
            return self.apply_local(edit).await;
        }
        let owner = edit_owner(&edit).clone();
        let up = self
            .upstreams
            .iter()
            .find(|u| u.is_routable(&owner))
            .ok_or_else(|| Error::UnknownUpstream(owner.clone()))?;
        let outcome = up.forward(&edit).await?;
        // Reflect the confirmed result into the local cache (monotonic upsert).
        match &outcome {
            EditOutcome::Sonar(s) => self.db.put_sonar(s.clone()).await?,
            EditOutcome::Area(a) => self.db.put_area(a.clone()).await?,
        }
        Ok(outcome)
    }

    /// Apply an edit to a locally-owned resource, mutating the DB.
    async fn apply_local(&self, edit: Edit) -> Result<EditOutcome> {
        match edit {
            Edit::Sonar(id, e) => {
                let cur = self.db.get_sonar(&id).await?;
                let mut area = cur.area().clone();
                let mut parent = cur.parent().cloned();
                let mut title = cur.title().to_string();
                let mut description = cur.description().to_string();
                let mut show_on = cur.show_on();
                let mut do_on = cur.do_on();
                let mut due_on = cur.due_on();
                let mut state = cur.state().clone();
                let mut history = cur.history().to_vec();
                let now = bumped(cur.updated_on());
                match e {
                    SonarEdit::Title(t) => title = t,
                    SonarEdit::Description(d) => description = d,
                    SonarEdit::ShowOn(x) => show_on = x,
                    SonarEdit::DoOn(x) => do_on = x,
                    SonarEdit::DueOn(x) => due_on = x,
                    SonarEdit::Parent(p) => parent = p,
                    SonarEdit::Area(a) => area = a,
                    SonarEdit::State(s) => {
                        history.push(SonarHistory::new(Some(state.clone()), s.clone(), now));
                        state = s;
                    }
                    SonarEdit::Relate(other) => self.db.relate(&id, &other).await?,
                    SonarEdit::Unrelate(other) => self.db.unrelate(&id, &other).await?,
                    SonarEdit::Block(other) => self.db.block(&id, &other).await?,
                    SonarEdit::Unblock(other) => self.db.unblock(&id, &other).await?,
                }
                check_dates(show_on, do_on, due_on)?;
                let updated = Sonar::new(
                    id,
                    area,
                    parent,
                    title,
                    description,
                    cur.created_on(),
                    now,
                    show_on,
                    do_on,
                    due_on,
                    state,
                    history,
                );
                self.db.put_sonar(updated.clone()).await?;
                Ok(EditOutcome::Sonar(updated))
            }
            Edit::Area(id, e) => {
                let cur = self.db.get_area(&id).await?;
                let mut parent = cur.parent().cloned();
                let mut name = cur.name().to_string();
                let now = bumped(cur.updated_on());
                match e {
                    AreaEdit::Name(n) => name = n,
                    AreaEdit::Parent(p) => parent = p,
                }
                let updated = Area::new(id, parent, name, cur.created_on(), now, cur.archived_on());
                self.db.put_area(updated.clone()).await?;
                Ok(EditOutcome::Area(updated))
            }
        }
    }

    async fn mint_sonar_id(&self) -> Result<SonarId> {
        for _ in 0..ID_ALLOC_ATTEMPTS {
            let id = SonarId {
                origin: self.origin.clone(),
                inner: random_inner(),
            };
            if !self.db.contains_sonar(&id).await? {
                return Ok(id);
            }
        }
        Err(Error::Storage(
            "failed to allocate a unique sonar id".into(),
        ))
    }

    async fn mint_area_id(&self) -> Result<AreaId> {
        for _ in 0..ID_ALLOC_ATTEMPTS {
            let id = AreaId {
                origin: self.origin.clone(),
                inner: random_inner(),
            };
            if !self.db.contains_area(&id).await? {
                return Ok(id);
            }
        }
        Err(Error::Storage("failed to allocate a unique area id".into()))
    }

    // ----- Upstream-facing service surface -----
    // The in-process equivalent of the `UpstreamServer` HTTP endpoints. Both
    // `HttpTransport` (via HTTP handlers) and `CoreTransport` call these on the
    // *remote* core when servicing a downstream's request.

    /// Produce a snapshot of this server's resources changed since `since`, for
    /// a downstream's refresh. (Incremental `since` filtering is a future
    /// optimization; for now the full mirror is returned.)
    pub(crate) async fn serve_snapshot(&self, since: Timestamp) -> Result<Snapshot> {
        Ok(Snapshot {
            since,
            sonars: self.db.query_sonars(&Query::All).await?,
            areas: self.db.query_areas(&Query::All).await?,
            blockers: self.db.blockers().await?,
            relations: self.db.relations().await?,
        })
    }

    /// Service an edit forwarded from a downstream: apply it (routing locally or
    /// onward) and return the edited resource.
    pub(crate) async fn serve_forward(&self, edit: &Edit) -> Result<EditOutcome> {
        self.apply(edit.clone()).await
    }

    /// Serve this server's published reachability set to a downstream — one
    /// hop, no recursion (the distance-vector read in origin-discovery.md).
    pub(crate) async fn serve_discover(&self, _cached: bool) -> Result<Vec<Origin>> {
        Ok(self.published.lock().unwrap().clone())
    }

    /// Wire up an additional upstream after construction. Test-only: production
    /// upstreams are fixed at `new`; tests use this to build cyclic/diamond
    /// topologies that can't be constructed in dependency order.
    #[cfg(test)]
    pub(crate) fn add_upstream(&mut self, upstream: Upstream) {
        self.upstreams.push(upstream);
    }
}

fn random_inner() -> u64 {
    loop {
        let inner = rand::random::<u64>();
        if inner != 0 {
            return inner;
        }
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
        c.create_area(NewArea {
            parent: None,
            name: name.into(),
        })
        .await
        .unwrap()
        .id()
        .clone()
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
        assert_eq!(
            s.id().origin,
            oid("home"),
            "minted with this server's origin"
        );
        assert_ne!(s.id().inner, 0, "minted ids are nonzero");
        assert_eq!(s.title(), "task");
        assert_eq!(s.state(), &SonarState::Open(SonarOpenSubstate::Inactive));
        assert_eq!(c.get_sonar(s.id()).await.unwrap(), s);
    }

    #[tokio::test]
    async fn get_missing_sonar_is_not_found() {
        let c = core();
        assert!(matches!(
            c.get_sonar(&sid("home", 0)).await,
            Err(Error::SonarNotFound(_))
        ));
    }

    #[tokio::test]
    async fn edit_sonar_updates_field_and_bumps_updated_on() {
        let c = core();
        let a = area(&c, "inbox").await;
        let s = sonar(&c, &a, "old").await;
        let edited = c
            .edit_sonar(s.id().clone(), SonarEdit::Title("new".into()))
            .await
            .unwrap();
        assert_eq!(edited.title(), "new");
        assert!(edited.updated_on() >= s.updated_on());
    }

    #[tokio::test]
    async fn state_transition_is_recorded_in_history() {
        let c = core();
        let a = area(&c, "inbox").await;
        let s = sonar(&c, &a, "task").await;
        let done = SonarState::Closed(SonarClosedSubstate::Complete);
        let edited = c
            .edit_sonar(s.id().clone(), SonarEdit::State(done.clone()))
            .await
            .unwrap();
        assert_eq!(edited.state(), &done);
        assert!(!edited.history().is_empty(), "state changes append history");
    }

    #[tokio::test]
    async fn rejects_out_of_order_dates() {
        // NOTES.md: show <= do <= due.
        let c = core();
        let a = area(&c, "inbox").await;
        let s = sonar(&c, &a, "task").await;
        c.edit_sonar(s.id().clone(), SonarEdit::ShowOn(Some(ts(300))))
            .await
            .unwrap();
        let res = c
            .edit_sonar(s.id().clone(), SonarEdit::DueOn(Some(ts(100))))
            .await;
        assert!(matches!(res, Err(Error::Invalid(_))));
    }

    #[tokio::test]
    async fn create_and_edit_area() {
        let c = core();
        let a = c
            .create_area(NewArea {
                parent: None,
                name: "home".into(),
            })
            .await
            .unwrap();
        assert_eq!(a.id().origin, oid("home"));
        assert_ne!(a.id().inner, 0, "minted ids are nonzero");
        let renamed = c
            .edit_area(a.id().clone(), AreaEdit::Name("house".into()))
            .await
            .unwrap();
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
        c.edit_sonar(x.id().clone(), SonarEdit::Block(y.id().clone()))
            .await
            .unwrap();
        let blocked = c
            .query_sonars(&Query::Predicate(SonarPredicate::Rel(RelMatch::IsBlocked)))
            .await
            .unwrap();
        assert_eq!(id_set(&blocked), HashSet::from([x.id().clone()]));
    }
}
