//! Shared test helpers (compiled only under `cfg(test)`).
//!
//! Builders for the `sonar-common` value types (whose fields are private), plus
//! id/timestamp constructors and an in-memory `Database`. Keeps the test suites
//! terse and consistent.

use std::collections::HashSet;
use std::path::Path;

use jiff::Timestamp;

use sonar_common::{Area, AreaId, OriginId, Sonar, SonarId, SonarOpenSubstate, SonarState};

use crate::db::Database;
use crate::upstream::Snapshot;

/// An `OriginId` from a short string.
pub(crate) fn oid(s: &str) -> OriginId {
    OriginId::new(s)
}

/// A `SonarId` in `origin` with local number `n`.
pub(crate) fn sid(origin: &str, n: u64) -> SonarId {
    SonarId {
        origin: oid(origin),
        inner: n,
    }
}

/// An `AreaId` in `origin` with local number `n`.
pub(crate) fn aid(origin: &str, n: u64) -> AreaId {
    AreaId {
        origin: oid(origin),
        inner: n,
    }
}

/// A fixed `Timestamp` `secs` after the Unix epoch (deterministic, no clock).
pub(crate) fn ts(secs: i64) -> Timestamp {
    Timestamp::from_second(secs).unwrap()
}

/// A fresh in-memory SQLite-backed `Database`.
pub(crate) fn mem_db() -> Database {
    Database::open(Path::new(":memory:")).unwrap()
}

/// An empty snapshot at the epoch (for `StubTransport`).
pub(crate) fn empty_snapshot() -> Snapshot {
    Snapshot {
        since: ts(0),
        sonars: Vec::new(),
        areas: Vec::new(),
        blockers: Vec::new(),
        relations: Vec::new(),
    }
}

/// The set of ids in a slice of sonars (order-insensitive comparison).
pub(crate) fn id_set(sonars: &[Sonar]) -> HashSet<SonarId> {
    sonars.iter().map(|s| s.id().clone()).collect()
}

/// The set of ids in a slice of areas.
pub(crate) fn area_id_set(areas: &[Area]) -> HashSet<AreaId> {
    areas.iter().map(|a| a.id().clone()).collect()
}

/// Builder for `Sonar` test values. Defaults: empty title/description, no
/// parent, no dates, `Open(Inactive)`, timestamps at the epoch.
#[derive(Clone)]
pub(crate) struct SonarBuilder {
    id: SonarId,
    area: AreaId,
    parent: Option<SonarId>,
    title: String,
    description: String,
    created_on: Timestamp,
    updated_on: Timestamp,
    show_on: Option<Timestamp>,
    do_on: Option<Timestamp>,
    due_on: Option<Timestamp>,
    state: SonarState,
}

impl SonarBuilder {
    pub(crate) fn new(id: SonarId, area: AreaId) -> Self {
        Self {
            id,
            area,
            parent: None,
            title: String::new(),
            description: String::new(),
            created_on: ts(0),
            updated_on: ts(0),
            show_on: None,
            do_on: None,
            due_on: None,
            state: SonarState::Open(SonarOpenSubstate::Inactive),
        }
    }

    pub(crate) fn title(mut self, t: &str) -> Self {
        self.title = t.into();
        self
    }

    pub(crate) fn description(mut self, d: &str) -> Self {
        self.description = d.into();
        self
    }

    pub(crate) fn parent(mut self, p: SonarId) -> Self {
        self.parent = Some(p);
        self
    }

    pub(crate) fn state(mut self, s: SonarState) -> Self {
        self.state = s;
        self
    }

    pub(crate) fn show(mut self, t: Timestamp) -> Self {
        self.show_on = Some(t);
        self
    }

    pub(crate) fn doo(mut self, t: Timestamp) -> Self {
        self.do_on = Some(t);
        self
    }

    pub(crate) fn due(mut self, t: Timestamp) -> Self {
        self.due_on = Some(t);
        self
    }

    pub(crate) fn updated(mut self, t: Timestamp) -> Self {
        self.updated_on = t;
        self
    }

    pub(crate) fn build(self) -> Sonar {
        Sonar::new(
            self.id,
            self.area,
            self.parent,
            self.title,
            self.description,
            self.created_on,
            self.updated_on,
            self.show_on,
            self.do_on,
            self.due_on,
            self.state,
            Vec::new(),
        )
    }
}

/// Builder for `Area` test values.
#[derive(Clone)]
pub(crate) struct AreaBuilder {
    id: AreaId,
    parent: Option<AreaId>,
    name: String,
    created_on: Timestamp,
    updated_on: Timestamp,
    archived_on: Option<Timestamp>,
}

impl AreaBuilder {
    pub(crate) fn new(id: AreaId) -> Self {
        Self {
            id,
            parent: None,
            name: String::new(),
            created_on: ts(0),
            updated_on: ts(0),
            archived_on: None,
        }
    }

    pub(crate) fn name(mut self, n: &str) -> Self {
        self.name = n.into();
        self
    }

    pub(crate) fn parent(mut self, p: AreaId) -> Self {
        self.parent = Some(p);
        self
    }

    pub(crate) fn archived(mut self, t: Timestamp) -> Self {
        self.archived_on = Some(t);
        self
    }

    pub(crate) fn build(self) -> Area {
        Area::new(
            self.id,
            self.parent,
            self.name,
            self.created_on,
            self.updated_on,
            self.archived_on,
        )
    }
}
