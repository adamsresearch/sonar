//! Query AST for Sonar.
//!
//! This module is pure data: it describes *what* to match, never *how* to
//! execute it. Only `Database` knows how to run a query (it has the area tree
//! and relation graph), so there is deliberately no evaluator here — clients
//! and the CLI construct these values and hand them to the server.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{AreaId, OriginId, SonarId, SonarState};

/// A boolean tree of predicates over a single entity kind `P`.
///
/// Generic over the predicate type so the same combinator structure backs both
/// `SonarQuery` and `AreaQuery` (the two things `Database` can query).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Query<P> {
    /// Matches everything.
    All,
    Predicate(P),
    Not(Box<Query<P>>),
    And(Vec<Query<P>>),
    Or(Vec<Query<P>>),
}

pub type SonarQuery = Query<SonarPredicate>;
pub type AreaQuery = Query<AreaPredicate>;

/// A single condition over a `Sonar`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SonarPredicate {
    Title(StrMatch),
    Description(StrMatch),
    Origin(OriginId),
    Area(AreaMatch),
    State(StateMatch),
    Show(DateMatch),
    Do(DateMatch),
    Due(DateMatch),
    Created(DateMatch),
    Updated(DateMatch),
    Rel(RelMatch),
}

/// A single condition over an `Area`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AreaPredicate {
    Name(StrMatch),
    Origin(OriginId),
    Parent(AreaParentMatch),
    Created(DateMatch),
    Updated(DateMatch),
    /// `IsSet` => archived, `IsUnset` => live.
    Archived(DateMatch),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrMatch {
    Eq(String),
    Contains(String),
    StartsWith(String),
    EndsWith(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateMatch {
    Before(Timestamp),
    After(Timestamp),
    Between(Timestamp, Timestamp),
    /// The (optional) date is present.
    IsSet,
    /// The (optional) date is absent.
    IsUnset,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AreaMatch {
    /// Exactly this area.
    Is(AreaId),
    /// This area or any of its descendants.
    Under(AreaId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StateMatch {
    Is(SonarState),
    OneOf(Vec<SonarState>),
    IsOpen,
    IsClosed,
    IsArchived,
}

/// Relationship conditions. `SonarId`-valued variants ask "does this sonar
/// stand in the named relation to that one?"; the bare variants ask about the
/// existence of any such relation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelMatch {
    HasParent,
    ParentIs(SonarId),
    HasChildren,
    Blocks(SonarId),
    IsBlockedBy(SonarId),
    IsBlocked,
    RelatedTo(SonarId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AreaParentMatch {
    IsRoot,
    HasParent,
    ParentIs(AreaId),
    /// This area sits under the given area (any depth).
    Under(AreaId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQueryId(u64);

/// A named, persisted view: a filter plus presentation (sort + grouping).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQuery {
    id: SavedQueryId,
    name: String,
    filter: SonarQuery,
    sort: Vec<SortKey>,
    group_by: Option<GroupKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortKey {
    field: SortField,
    direction: SortDirection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortField {
    Title,
    Created,
    Updated,
    Show,
    Do,
    Due,
    State,
    Area,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortDirection {
    Ascending,
    Descending,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupKey {
    Area,
    State,
    Parent,
}
