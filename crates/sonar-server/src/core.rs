use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use sonar_common::query::{AreaQuery, SonarQuery};
use sonar_common::{Area, AreaId, OriginId, Sonar, SonarId, SonarState};

use crate::db::Database;
use crate::error::Result;
use crate::upstream::Upstream;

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

    /// Pull a fresh copy of one upstream, dedup against the DB, and reconcile.
    pub(crate) async fn refresh(&self, origin: &OriginId) -> Result<()> {
        todo!()
    }

    /// Refresh every upstream (periodic tick, or when one is marked dirty).
    pub(crate) async fn refresh_all(&self) -> Result<()> {
        todo!()
    }

    /// Route an edit to the local DB or the owning upstream. Upstream edits
    /// return the edited resource, which is then pushed into the DB.
    async fn apply(&self, edit: Edit) -> Result<EditOutcome> {
        todo!()
    }
}
