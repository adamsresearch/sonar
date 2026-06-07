use jiff::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SonarId(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginId(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaId(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SonarOpenSubstate {
    Active,
    Inactive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SonarClosedSubstate {
    Complete,
    Incomplete
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SonarState {
    Open(SonarOpenSubstate),
    Closed(SonarClosedSubstate),
    Archived
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sonar {
    id: SonarId,
    origin: OriginId,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SonarHistory {
    from_state: Option<SonarState>,
    to_state: SonarState
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    id: AreaId,
    parent: Option<AreaId>,
    name: String
}
