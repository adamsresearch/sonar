use sonar_common::{AreaId, OriginId, SonarId};

/// Crate-wide error type. Every fallible `Core`/`Database`/`Upstream` method
/// returns `Result<T>`.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("sonar not found: {0}")]
    SonarNotFound(SonarId),

    #[error("area not found: {0}")]
    AreaNotFound(AreaId),

    /// An edit violated an invariant (e.g. show/do/due ordering, or a
    /// parent/child cycle).
    #[error("invalid edit: {0}")]
    Invalid(String),

    /// Referenced an origin that is neither local nor a known upstream.
    #[error("unknown upstream: {0}")]
    UnknownUpstream(OriginId),

    #[error("upstream request failed: {0}")]
    Upstream(#[from] reqwest::Error),

    /// Transport-level failure independent of the HTTP client (e.g. a simulated
    /// broken link in tests, or a non-`reqwest` wire error). Part of the
    /// `Transport` trait's contract; only the test transports construct it today.
    #[allow(dead_code)]
    #[error("transport error: {0}")]
    Transport(String),

    /// A failed query against the local store.
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),

    /// Non-query persistence failure in the local store (corrupt row, id
    /// allocation exhaustion).
    #[error("storage error: {0}")]
    Storage(String),
}

pub(crate) type Result<T> = std::result::Result<T, Error>;
