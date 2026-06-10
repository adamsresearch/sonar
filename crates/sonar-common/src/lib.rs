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
    #[serde(with = "hex_u64")]
    pub inner: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AreaId {
    pub origin: OriginId,
    #[serde(with = "hex_u64")]
    pub inner: u64,
}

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
            id,
            area,
            parent,
            title,
            description,
            created_on,
            updated_on,
            show_on,
            do_on,
            due_on,
            state,
            history,
        }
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
    pub fn new(
        id: AreaId,
        parent: Option<AreaId>,
        name: String,
        created_on: Timestamp,
        updated_on: Timestamp,
        archived_on: Option<Timestamp>,
    ) -> Self {
        Area {
            id,
            parent,
            name,
            created_on,
            updated_on,
            archived_on,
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
    fn ids_serialize_inner_as_fixed_width_hex() {
        let id = SonarId {
            origin: OriginId::new("home"),
            inner: 0x2a,
        };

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
