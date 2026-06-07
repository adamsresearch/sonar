use std::path::Path;

use sonar_common::query::{AreaQuery, SonarQuery};
use sonar_common::{Area, AreaId, Sonar, SonarId};

use crate::error::Result;

// Handles:
// - SQLite serialization
// - query execution
// - DB interfacing
pub(crate) struct Database {}

impl Database {
    /// Open (creating if absent) the SQLite-backed store at `path`.
    pub(crate) fn open(path: &Path) -> Result<Self> {
        todo!()
    }

    /// Insert or overwrite a sonar (used for local creates/edits and for
    /// pushing reconciled upstream resources).
    pub(crate) async fn put_sonar(&self, sonar: Sonar) -> Result<()> {
        todo!()
    }

    pub(crate) async fn get_sonar(&self, id: &SonarId) -> Result<Sonar> {
        todo!()
    }

    pub(crate) async fn query_sonars(&self, query: &SonarQuery) -> Result<Vec<Sonar>> {
        todo!()
    }

    pub(crate) async fn put_area(&self, area: Area) -> Result<()> {
        todo!()
    }

    pub(crate) async fn get_area(&self, id: &AreaId) -> Result<Area> {
        todo!()
    }

    pub(crate) async fn query_areas(&self, query: &AreaQuery) -> Result<Vec<Area>> {
        todo!()
    }

    pub(crate) async fn relate(&self, a: &SonarId, b: &SonarId) -> Result<()> {
        todo!()
    }

    pub(crate) async fn unrelate(&self, a: &SonarId, b: &SonarId) -> Result<()> {
        todo!()
    }

    /// Record that `sonar` is blocked by `blocked_by`.
    pub(crate) async fn block(&self, sonar: &SonarId, blocked_by: &SonarId) -> Result<()> {
        todo!()
    }

    pub(crate) async fn unblock(&self, sonar: &SonarId, blocked_by: &SonarId) -> Result<()> {
        todo!()
    }
}
