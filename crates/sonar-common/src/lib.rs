use std::fmt;
use std::marker::PhantomData;
use std::str::FromStr;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

#[cfg(feature = "http")]
pub mod http;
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

impl fmt::Display for OriginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Any string is a valid origin (infallible; exists so argument parsers can
/// accept an `OriginId` directly).
impl FromStr for OriginId {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(OriginId::new(s))
    }
}

/// Marker for `Id<SonarKind>` (= `SonarId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SonarKind {}

/// Marker for `Id<AreaKind>` (= `AreaId`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AreaKind {}

/// A resource id: a resource's own number within its origin. The kind marker
/// keeps sonar and area ids from being mixed up while sharing one
/// implementation of construction, parsing, and formatting.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Id<K> {
    pub origin: OriginId,
    #[serde(with = "hex_u64")]
    pub inner: u64,
    #[serde(skip)]
    _kind: PhantomData<K>,
}

pub type SonarId = Id<SonarKind>;
pub type AreaId = Id<AreaKind>;

impl<K> Id<K> {
    pub fn new(origin: OriginId, inner: u64) -> Self {
        Id {
            origin,
            inner,
            _kind: PhantomData,
        }
    }

    /// Assemble an id from an origin string and a hex-encoded inner number
    /// (with or without a `0x` prefix), e.g. from two URL path segments.
    pub fn from_parts(origin: impl Into<String>, inner_hex: &str) -> Result<Self, ParseIdError> {
        let origin = origin.into();
        if origin.is_empty() {
            return Err(ParseIdError("id origin cannot be empty".to_string()));
        }
        let hex = inner_hex.strip_prefix("0x").unwrap_or(inner_hex);
        let inner = u64::from_str_radix(hex, 16)
            .map_err(|e| ParseIdError(format!("invalid hex id '{inner_hex}': {e}")))?;
        Ok(Id::new(OriginId::new(origin), inner))
    }

    /// The id as URL path segments: `origin/0123456789abcdef`.
    pub fn path(&self) -> String {
        format!("{}/{:016x}", self.origin.as_str(), self.inner)
    }
}

/// `origin:0123456789abcdef`.
impl<K> fmt::Display for Id<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{:016x}", self.origin.as_str(), self.inner)
    }
}

/// Parses `origin:hex` or `origin/hex`, hex with or without a `0x` prefix.
impl<K> FromStr for Id<K> {
    type Err = ParseIdError;

    fn from_str(raw: &str) -> Result<Self, ParseIdError> {
        let Some((origin, inner)) = raw.split_once(':').or_else(|| raw.split_once('/')) else {
            return Err(ParseIdError(format!(
                "id '{raw}' must look like origin:inner"
            )));
        };
        Id::from_parts(origin, inner)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseIdError(String);

impl fmt::Display for ParseIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseIdError {}

mod hex_u64 {
    use std::fmt;

    use serde::de::{Error, Visitor};
    use serde::{Deserializer, Serializer};

    pub fn serialize<S>(value: &u64, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&format!("{value:016x}"))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<u64, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_any(HexU64Visitor)
    }

    struct HexU64Visitor;

    impl<'de> Visitor<'de> for HexU64Visitor {
        type Value = u64;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a u64 hex string")
        }

        fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
            Ok(value)
        }

        fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E>
        where
            E: Error,
        {
            u64::try_from(value).map_err(|_| E::custom("id cannot be negative"))
        }

        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
        where
            E: Error,
        {
            let value = value.strip_prefix("0x").unwrap_or(value);
            u64::from_str_radix(value, 16).map_err(E::custom)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SonarOpenSubstate {
    Active,
    Inactive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SonarClosedSubstate {
    Complete,
    Incomplete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SonarState {
    Open(SonarOpenSubstate),
    Closed(SonarClosedSubstate),
    Archived,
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
    history: Vec<SonarHistory>,
}

impl Sonar {
    /// A sonar with the given identity and title. Everything else defaults: no
    /// parent, empty description, no dates, `Open(Inactive)`, empty history,
    /// `updated_on == created_on`. Refine with the `with_*` setters.
    pub fn new(id: SonarId, area: AreaId, title: String, created_on: Timestamp) -> Self {
        Sonar {
            id,
            area,
            parent: None,
            title,
            description: String::new(),
            created_on,
            updated_on: created_on,
            show_on: None,
            do_on: None,
            due_on: None,
            state: SonarState::Open(SonarOpenSubstate::Inactive),
            history: Vec::new(),
        }
    }

    pub fn with_area(self, area: AreaId) -> Self {
        Sonar { area, ..self }
    }

    pub fn with_parent(self, parent: Option<SonarId>) -> Self {
        Sonar { parent, ..self }
    }

    pub fn with_title(self, title: String) -> Self {
        Sonar { title, ..self }
    }

    pub fn with_description(self, description: String) -> Self {
        Sonar {
            description,
            ..self
        }
    }

    pub fn with_updated_on(self, updated_on: Timestamp) -> Self {
        Sonar { updated_on, ..self }
    }

    pub fn with_show_on(self, show_on: Option<Timestamp>) -> Self {
        Sonar { show_on, ..self }
    }

    pub fn with_do_on(self, do_on: Option<Timestamp>) -> Self {
        Sonar { do_on, ..self }
    }

    pub fn with_due_on(self, due_on: Option<Timestamp>) -> Self {
        Sonar { due_on, ..self }
    }

    /// Set the state without recording history (e.g. when decoding a stored
    /// sonar). For a user-visible transition use `with_state_transition`.
    pub fn with_state(self, state: SonarState) -> Self {
        Sonar { state, ..self }
    }

    /// Record a state transition: appends a history entry and sets the state.
    pub fn with_state_transition(mut self, to: SonarState, at: Timestamp) -> Self {
        self.history
            .push(SonarHistory::new(Some(self.state), to.clone(), at));
        self.state = to;
        self
    }

    pub fn with_history(self, history: Vec<SonarHistory>) -> Self {
        Sonar { history, ..self }
    }

    pub fn id(&self) -> &SonarId {
        &self.id
    }
    pub fn area(&self) -> &AreaId {
        &self.area
    }
    pub fn parent(&self) -> Option<&SonarId> {
        self.parent.as_ref()
    }
    pub fn title(&self) -> &str {
        &self.title
    }
    pub fn description(&self) -> &str {
        &self.description
    }
    pub fn created_on(&self) -> Timestamp {
        self.created_on
    }
    pub fn updated_on(&self) -> Timestamp {
        self.updated_on
    }
    pub fn show_on(&self) -> Option<Timestamp> {
        self.show_on
    }
    pub fn do_on(&self) -> Option<Timestamp> {
        self.do_on
    }
    pub fn due_on(&self) -> Option<Timestamp> {
        self.due_on
    }
    pub fn state(&self) -> &SonarState {
        &self.state
    }
    pub fn history(&self) -> &[SonarHistory] {
        &self.history
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SonarHistory {
    from_state: Option<SonarState>,
    to_state: SonarState,
    at: Timestamp,
}

impl SonarHistory {
    pub fn new(from_state: Option<SonarState>, to_state: SonarState, at: Timestamp) -> Self {
        SonarHistory {
            from_state,
            to_state,
            at,
        }
    }

    pub fn from_state(&self) -> Option<&SonarState> {
        self.from_state.as_ref()
    }
    pub fn to_state(&self) -> &SonarState {
        &self.to_state
    }
    pub fn at(&self) -> Timestamp {
        self.at
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    id: AreaId,
    parent: Option<AreaId>,
    name: String,
    created_on: Timestamp,
    updated_on: Timestamp,
    // if not none, is archived
    archived_on: Option<Timestamp>,
}

impl Area {
    /// An area with the given identity and name. Defaults: no parent, not
    /// archived, `updated_on == created_on`. Refine with the `with_*` setters.
    pub fn new(id: AreaId, name: String, created_on: Timestamp) -> Self {
        Area {
            id,
            parent: None,
            name,
            created_on,
            updated_on: created_on,
            archived_on: None,
        }
    }

    pub fn with_parent(self, parent: Option<AreaId>) -> Self {
        Area { parent, ..self }
    }

    pub fn with_name(self, name: String) -> Self {
        Area { name, ..self }
    }

    pub fn with_updated_on(self, updated_on: Timestamp) -> Self {
        Area { updated_on, ..self }
    }

    pub fn with_archived_on(self, archived_on: Option<Timestamp>) -> Self {
        Area {
            archived_on,
            ..self
        }
    }

    pub fn id(&self) -> &AreaId {
        &self.id
    }
    pub fn parent(&self) -> Option<&AreaId> {
        self.parent.as_ref()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn created_on(&self) -> Timestamp {
        self.created_on
    }
    pub fn updated_on(&self) -> Timestamp {
        self.updated_on
    }
    pub fn archived_on(&self) -> Option<Timestamp> {
        self.archived_on
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{AreaId, OriginId, SonarId};

    #[test]
    fn ids_display_and_parse_roundtrip() {
        let id = SonarId::new(OriginId::new("home"), 0x2a);
        assert_eq!(id.to_string(), "home:000000000000002a");
        assert_eq!("home:000000000000002a".parse::<SonarId>().unwrap(), id);
        assert_eq!("home/0x2a".parse::<SonarId>().unwrap(), id);
        assert_eq!(id.path(), "home/000000000000002a");
        assert!("no-separator".parse::<SonarId>().is_err());
        assert!(":2a".parse::<SonarId>().is_err());
    }

    #[test]
    fn ids_serialize_inner_as_fixed_width_hex() {
        let id = SonarId::new(OriginId::new("home"), 0x2a);

        assert_eq!(
            serde_json::to_value(&id).unwrap(),
            json!({ "origin": "home", "inner": "000000000000002a" })
        );
    }

    #[test]
    fn ids_deserialize_hex_inner() {
        let id: AreaId =
            serde_json::from_value(json!({ "origin": "home", "inner": "000000000000002a" }))
                .unwrap();

        assert_eq!(id.origin, OriginId::new("home"));
        assert_eq!(id.inner, 0x2a);
    }
}
