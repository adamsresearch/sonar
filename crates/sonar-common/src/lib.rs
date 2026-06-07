use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub mod query;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OriginId(String);

impl OriginId {
    pub fn new(id: impl Into<String>) -> Self {
        OriginId(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SonarId {
    pub origin: OriginId,
    pub inner: u64
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AreaId {
    pub origin: OriginId,
    pub inner: u64
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SonarOpenSubstate {
    Active,
    Inactive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SonarClosedSubstate {
    Complete,
    Incomplete
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SonarState {
    Open(SonarOpenSubstate),
    Closed(SonarClosedSubstate),
    Archived
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sonar {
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
    history: Vec<SonarHistory>
}

impl Sonar {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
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
        history: Vec<SonarHistory>,
    ) -> Self {
        Sonar {
            id, area, parent, title, description, created_on, updated_on,
            show_on, do_on, due_on, state, history,
        }
    }

    pub fn id(&self) -> &SonarId { &self.id }
    pub fn area(&self) -> &AreaId { &self.area }
    pub fn parent(&self) -> Option<&SonarId> { self.parent.as_ref() }
    pub fn title(&self) -> &str { &self.title }
    pub fn description(&self) -> &str { &self.description }
    pub fn created_on(&self) -> Timestamp { self.created_on }
    pub fn updated_on(&self) -> Timestamp { self.updated_on }
    pub fn show_on(&self) -> Option<Timestamp> { self.show_on }
    pub fn do_on(&self) -> Option<Timestamp> { self.do_on }
    pub fn due_on(&self) -> Option<Timestamp> { self.due_on }
    pub fn state(&self) -> &SonarState { &self.state }
    pub fn history(&self) -> &[SonarHistory] { &self.history }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SonarHistory {
    from_state: Option<SonarState>,
    to_state: SonarState,
    at: Timestamp
}

impl SonarHistory {
    pub fn new(from_state: Option<SonarState>, to_state: SonarState, at: Timestamp) -> Self {
        SonarHistory { from_state, to_state, at }
    }

    pub fn from_state(&self) -> Option<&SonarState> { self.from_state.as_ref() }
    pub fn to_state(&self) -> &SonarState { &self.to_state }
    pub fn at(&self) -> Timestamp { self.at }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    id: AreaId,
    parent: Option<AreaId>,
    name: String,
    created_on: Timestamp,
    updated_on: Timestamp,
    // if not none, is archived
    archived_on: Option<Timestamp>
}

impl Area {
    pub fn new(
        id: AreaId,
        parent: Option<AreaId>,
        name: String,
        created_on: Timestamp,
        updated_on: Timestamp,
        archived_on: Option<Timestamp>,
    ) -> Self {
        Area { id, parent, name, created_on, updated_on, archived_on }
    }

    pub fn id(&self) -> &AreaId { &self.id }
    pub fn parent(&self) -> Option<&AreaId> { self.parent.as_ref() }
    pub fn name(&self) -> &str { &self.name }
    pub fn created_on(&self) -> Timestamp { self.created_on }
    pub fn updated_on(&self) -> Timestamp { self.updated_on }
    pub fn archived_on(&self) -> Option<Timestamp> { self.archived_on }
}
