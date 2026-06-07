use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub mod query;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OriginId(String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SonarId {
    pub origin: OriginId,
    pub inner: u64
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SonarHistory {
    from_state: Option<SonarState>,
    to_state: SonarState,
    at: Timestamp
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
