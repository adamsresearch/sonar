//! Shared test helpers (compiled only under `cfg(test)`).
//!
//! Builders for the `sonar-common` value types (whose fields are private), plus
//! id/timestamp constructors and an in-memory `Database`. Keeps the test suites
//! terse and consistent.

use std::collections::HashSet;
use std::path::Path;

use jiff::Timestamp;

use sonar_common::{Area, AreaId, OriginId, Sonar, SonarId, SonarState};

use crate::db::Database;
use crate::upstream::Snapshot;

/// An `OriginId` from a short string.
pub(crate) fn oid(s: &str) -> OriginId {
    OriginId::new(s)
}

/// A `SonarId` in `origin` with local number `n`.
pub(crate) fn sid(origin: &str, n: u64) -> SonarId {
    SonarId::new(oid(origin), n)
}

/// An `AreaId` in `origin` with local number `n`.
pub(crate) fn aid(origin: &str, n: u64) -> AreaId {
    AreaId::new(oid(origin), n)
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

/// Builder for `Sonar` test values: a thin `&str`-friendly veneer over
/// `Sonar::new` + `with_*`, anchored at the epoch (deterministic, no clock).
#[derive(Clone)]
pub(crate) struct SonarBuilder(Sonar);

impl SonarBuilder {
    pub(crate) fn new(id: SonarId, area: AreaId) -> Self {
        Self(Sonar::new(id, area, String::new(), ts(0)))
    }

    pub(crate) fn title(self, t: &str) -> Self {
        Self(self.0.with_title(t.into()))
    }

    pub(crate) fn parent(self, p: SonarId) -> Self {
        Self(self.0.with_parent(Some(p)))
    }

    pub(crate) fn state(self, s: SonarState) -> Self {
        Self(self.0.with_state(s))
    }

    pub(crate) fn show(self, t: Timestamp) -> Self {
        Self(self.0.with_show_on(Some(t)))
    }

    pub(crate) fn updated(self, t: Timestamp) -> Self {
        Self(self.0.with_updated_on(t))
    }

    pub(crate) fn build(self) -> Sonar {
        self.0
    }
}

/// Builder for `Area` test values.
#[derive(Clone)]
pub(crate) struct AreaBuilder(Area);

impl AreaBuilder {
    pub(crate) fn new(id: AreaId) -> Self {
        Self(Area::new(id, String::new(), ts(0)))
    }

    pub(crate) fn name(self, n: &str) -> Self {
        Self(self.0.with_name(n.into()))
    }

    pub(crate) fn parent(self, p: AreaId) -> Self {
        Self(self.0.with_parent(Some(p)))
    }

    pub(crate) fn archived(self, t: Timestamp) -> Self {
        Self(self.0.with_archived_on(Some(t)))
    }

    pub(crate) fn build(self) -> Area {
        self.0
    }
}
