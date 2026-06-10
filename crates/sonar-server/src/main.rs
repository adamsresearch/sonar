#![allow(dead_code)]

use std::env;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, Query as QueryParams, State};
use axum::http::{Request, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sonar_common::query::{AreaQuery, SonarQuery};
use sonar_common::{AreaId, OriginId, SonarId};
use tokio::net::TcpListener;

mod core;
mod db;
mod error;
mod transport;
mod upstream;

#[cfg(test)]
mod integration_tests;
#[cfg(test)]
mod testutil;

use crate::core::{AreaEdit, Core, Edit, NewArea, NewSonar, SonarEdit};
use crate::db::Database;
use crate::error::Error;
use crate::transport::HttpTransport;
use crate::upstream::Upstream;

#[derive(Debug, Clone, Deserialize)]
struct UpstreamConfig {
    origin: String,
    url: String,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default = "default_upstream_ttl_seconds")]
    ttl_seconds: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiKeyConfig {
    name: String,
    key: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ServerConfig {
    #[serde(default = "default_bind")]
    bind: String,
    port: u16,
    #[serde(default)]
    api_keys: Vec<ApiKeyConfig>,
}

#[derive(Debug, Clone, Deserialize)]
struct DatabaseConfig {
    path: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
struct Config {
    origin: String,
    database: DatabaseConfig,
    #[serde(default = "default_refresh_seconds")]
    refresh_seconds: u64,
    #[serde(default = "default_user_server")]
    user_server: ServerConfig,
    #[serde(default = "default_upstream_server")]
    upstream_server: ServerConfig,
    #[serde(default)]
    upstreams: Vec<UpstreamConfig>,
}

#[derive(Clone)]
struct AuthConfig {
    api_keys: Arc<Vec<ApiKeyConfig>>,
}

#[derive(Clone)]
struct AppState {
    core: Arc<Core>,
    role: ServerRole,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ServerRole {
    User,
    Upstream,
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    role: ServerRole,
    time: Timestamp,
    storage: &'static str,
    sync: core::SyncStatus,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: String,
}

#[derive(Debug, Deserialize)]
struct DiscoverRequest {
    #[serde(default)]
    cached: bool,
}

#[derive(Debug, Deserialize)]
struct RefreshRequest {
    origin: Option<OriginId>,
}

#[derive(Debug, Deserialize)]
struct SnapshotQuery {
    since: Timestamp,
}

#[derive(Debug, Deserialize)]
struct UpstreamDiscoverQuery {
    cached: Option<bool>,
}

struct UserServer {
    core: Arc<Core>,
    auth: AuthConfig,
}

impl UserServer {
    fn new(core: Arc<Core>, auth: AuthConfig) -> Self {
        Self { core, auth }
    }

    fn router(&self) -> Router {
        let state = AppState {
            core: self.core.clone(),
            role: ServerRole::User,
        };
        let protected = Router::new()
            .route("/v1/areas/query", post(query_areas))
            .route("/v1/areas", post(create_area))
            .route("/v1/areas/{origin}/{inner}", get(get_area))
            .route("/v1/areas/{origin}/{inner}/edit", post(edit_area))
            .route("/v1/sonars/query", post(query_sonars))
            .route("/v1/sonars", post(create_sonar))
            .route("/v1/sonars/{origin}/{inner}", get(get_sonar))
            .route("/v1/sonars/{origin}/{inner}/edit", post(edit_sonar))
            .route("/v1/sync/status", get(sync_status))
            .route("/v1/sync/discover", post(sync_discover))
            .route("/v1/sync/refresh", post(sync_refresh))
            .layer(middleware::from_fn_with_state(
                self.auth.clone(),
                require_api_key,
            ));

        Router::new()
            .route("/healthz", get(healthz))
            .merge(protected)
            .with_state(state)
    }
}

struct UpstreamServer {
    core: Arc<Core>,
    auth: AuthConfig,
}

impl UpstreamServer {
    fn new(core: Arc<Core>, auth: AuthConfig) -> Self {
        Self { core, auth }
    }

    fn router(&self) -> Router {
        let state = AppState {
            core: self.core.clone(),
            role: ServerRole::Upstream,
        };
        let protected = Router::new()
            .route("/upstream/v1/discover", get(upstream_discover))
            .route("/upstream/v1/snapshot", get(upstream_snapshot))
            .route("/upstream/v1/forward", post(upstream_forward))
            .layer(middleware::from_fn_with_state(
                self.auth.clone(),
                require_api_key,
            ));

        Router::new()
            .route("/healthz", get(healthz))
            .merge(protected)
            .with_state(state)
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = load_config()?;
    let db = Database::open(&config.database.path)?;
    let upstreams = config
        .upstreams
        .iter()
        .map(|up| {
            Upstream::new(
                OriginId::new(up.origin.clone()),
                Duration::from_secs(up.ttl_seconds),
                Box::new(HttpTransport::new(up.url.clone(), up.api_key.clone())),
            )
        })
        .collect();
    let core = Arc::new(Core::new(OriginId::new(config.origin), db, upstreams));

    let refresh_core = core.clone();
    let refresh_seconds = config.refresh_seconds.max(1);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(refresh_seconds));
        loop {
            tick.tick().await;
            if let Err(err) = refresh_core.discover(true).await {
                eprintln!("discovery failed: {err}");
            }
            if let Err(err) = refresh_core.refresh_all().await {
                eprintln!("refresh failed: {err}");
            }
        }
    });

    let user_addr = socket_addr(&config.user_server)?;
    let upstream_addr = socket_addr(&config.upstream_server)?;
    let user = UserServer::new(core.clone(), AuthConfig::new(config.user_server.api_keys));
    let upstream = UpstreamServer::new(core, AuthConfig::new(config.upstream_server.api_keys));

    let user_listener = TcpListener::bind(user_addr).await?;
    let upstream_listener = TcpListener::bind(upstream_addr).await?;

    println!("user server listening on http://{user_addr}");
    println!("upstream server listening on http://{upstream_addr}");

    tokio::try_join!(
        axum::serve(user_listener, user.router()),
        axum::serve(upstream_listener, upstream.router()),
    )?;
    Ok(())
}

fn load_config() -> Result<Config, Box<dyn std::error::Error>> {
    let path = env::args().nth(1).or_else(|| env::var("SONAR_CONFIG").ok());
    let Some(path) = path else {
        return Err("usage: sonar-server <config.toml> or set SONAR_CONFIG".into());
    };
    let raw = fs::read_to_string(path)?;
    Ok(toml::from_str(&raw)?)
}

fn socket_addr(config: &ServerConfig) -> Result<SocketAddr, std::net::AddrParseError> {
    format!("{}:{}", config.bind, config.port).parse()
}

fn default_bind() -> String {
    "127.0.0.1".to_string()
}

fn default_refresh_seconds() -> u64 {
    60
}

fn default_upstream_ttl_seconds() -> u64 {
    60
}

fn default_user_server() -> ServerConfig {
    ServerConfig {
        bind: default_bind(),
        port: 8080,
        api_keys: Vec::new(),
    }
}

fn default_upstream_server() -> ServerConfig {
    ServerConfig {
        bind: default_bind(),
        port: 8081,
        api_keys: Vec::new(),
    }
}

impl AuthConfig {
    fn new(api_keys: Vec<ApiKeyConfig>) -> Self {
        Self {
            api_keys: Arc::new(api_keys),
        }
    }

    fn is_allowed(&self, token: &str) -> bool {
        self.api_keys.is_empty()
            || self
                .api_keys
                .iter()
                .any(|configured| constant_time_eq(configured.key.as_bytes(), token.as_bytes()))
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    let len = a.len().max(b.len());
    for i in 0..len {
        let aa = a.get(i).copied().unwrap_or(0);
        let bb = b.get(i).copied().unwrap_or(0);
        diff |= usize::from(aa ^ bb);
    }
    diff == 0
}

async fn require_api_key(
    State(auth): State<AuthConfig>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));

    match token {
        Some(token) if auth.is_allowed(token) => next.run(req).await,
        _ if auth.api_keys.is_empty() => next.run(req).await,
        _ => (
            StatusCode::UNAUTHORIZED,
            Json(ErrorResponse {
                error: "missing or invalid API key".to_string(),
            }),
        )
            .into_response(),
    }
}

async fn healthz(State(state): State<AppState>) -> Response {
    match state.core.healthcheck_storage().await {
        Ok(()) => (
            StatusCode::OK,
            Json(HealthResponse {
                status: "ok",
                role: state.role,
                time: Timestamp::now(),
                storage: "ok",
                sync: state.core.sync_status(),
            }),
        )
            .into_response(),
        Err(err) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "unavailable",
                "role": state.role,
                "time": Timestamp::now(),
                "storage": "error",
                "error": err.to_string(),
            })),
        )
            .into_response(),
    }
}

async fn sync_status(State(state): State<AppState>) -> Json<core::SyncStatus> {
    Json(state.core.sync_status())
}

async fn sync_discover(
    State(state): State<AppState>,
    body: Option<Json<DiscoverRequest>>,
) -> Result<Json<Vec<core::Origin>>, ApiError> {
    let cached = body.map(|Json(req)| req.cached).unwrap_or(false);
    Ok(Json(state.core.discover(cached).await?))
}

async fn sync_refresh(
    State(state): State<AppState>,
    body: Option<Json<RefreshRequest>>,
) -> Result<StatusCode, ApiError> {
    match body.and_then(|Json(req)| req.origin) {
        Some(origin) => state.core.refresh(&origin).await?,
        None => state.core.refresh_all().await?,
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn query_areas(
    State(state): State<AppState>,
    Json(query): Json<AreaQuery>,
) -> Result<Json<Vec<sonar_common::Area>>, ApiError> {
    Ok(Json(state.core.query_areas(&query).await?))
}

async fn create_area(
    State(state): State<AppState>,
    Json(area): Json<NewArea>,
) -> Result<(StatusCode, Json<sonar_common::Area>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_area(area).await?),
    ))
}

async fn get_area(
    State(state): State<AppState>,
    Path((origin, inner)): Path<(String, String)>,
) -> Result<Json<sonar_common::Area>, ApiError> {
    let id = path_area_id(origin, inner)?;
    Ok(Json(state.core.get_area(&id).await?))
}

async fn edit_area(
    State(state): State<AppState>,
    Path((origin, inner)): Path<(String, String)>,
    Json(edit): Json<AreaEdit>,
) -> Result<Json<sonar_common::Area>, ApiError> {
    Ok(Json(
        state
            .core
            .edit_area(path_area_id(origin, inner)?, edit)
            .await?,
    ))
}

async fn query_sonars(
    State(state): State<AppState>,
    Json(query): Json<SonarQuery>,
) -> Result<Json<Vec<sonar_common::Sonar>>, ApiError> {
    Ok(Json(state.core.query_sonars(&query).await?))
}

async fn create_sonar(
    State(state): State<AppState>,
    Json(sonar): Json<NewSonar>,
) -> Result<(StatusCode, Json<sonar_common::Sonar>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_sonar(sonar).await?),
    ))
}

async fn get_sonar(
    State(state): State<AppState>,
    Path((origin, inner)): Path<(String, String)>,
) -> Result<Json<sonar_common::Sonar>, ApiError> {
    let id = path_sonar_id(origin, inner)?;
    Ok(Json(state.core.get_sonar(&id).await?))
}

async fn edit_sonar(
    State(state): State<AppState>,
    Path((origin, inner)): Path<(String, String)>,
    Json(edit): Json<SonarEdit>,
) -> Result<Json<sonar_common::Sonar>, ApiError> {
    Ok(Json(
        state
            .core
            .edit_sonar(path_sonar_id(origin, inner)?, edit)
            .await?,
    ))
}

fn path_area_id(origin: String, inner: String) -> Result<AreaId, ApiError> {
    Ok(AreaId {
        origin: OriginId::new(origin),
        inner: parse_inner_hex(&inner)?,
    })
}

fn path_sonar_id(origin: String, inner: String) -> Result<SonarId, ApiError> {
    Ok(SonarId {
        origin: OriginId::new(origin),
        inner: parse_inner_hex(&inner)?,
    })
}

fn parse_inner_hex(inner: &str) -> Result<u64, ApiError> {
    let inner = inner.strip_prefix("0x").unwrap_or(inner);
    u64::from_str_radix(inner, 16)
        .map_err(|err| ApiError(Error::Invalid(format!("invalid hex id '{inner}': {err}"))))
}

async fn upstream_discover(
    State(state): State<AppState>,
    QueryParams(query): QueryParams<UpstreamDiscoverQuery>,
) -> Result<Json<Vec<core::Origin>>, ApiError> {
    Ok(Json(
        state
            .core
            .serve_discover(query.cached.unwrap_or(true))
            .await?,
    ))
}

async fn upstream_snapshot(
    State(state): State<AppState>,
    QueryParams(query): QueryParams<SnapshotQuery>,
) -> Result<Json<upstream::Snapshot>, ApiError> {
    Ok(Json(state.core.serve_snapshot(query.since).await?))
}

async fn upstream_forward(
    State(state): State<AppState>,
    Json(edit): Json<Edit>,
) -> Result<Json<core::EditOutcome>, ApiError> {
    Ok(Json(state.core.serve_forward(&edit).await?))
}

struct ApiError(Error);

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        ApiError(error)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            Error::SonarNotFound(_) | Error::AreaNotFound(_) | Error::UnknownUpstream(_) => {
                StatusCode::NOT_FOUND
            }
            Error::Invalid(_) => StatusCode::BAD_REQUEST,
            Error::Upstream(_) | Error::Transport(_) => StatusCode::BAD_GATEWAY,
            Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        (
            status,
            Json(ErrorResponse {
                error: self.0.to_string(),
            }),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;

    fn test_core() -> Arc<Core> {
        Arc::new(Core::new(
            OriginId::new("test"),
            Database::open(std::path::Path::new(":memory:")).unwrap(),
            Vec::new(),
        ))
    }

    fn test_user_router() -> Router {
        UserServer::new(
            test_core(),
            AuthConfig::new(vec![ApiKeyConfig {
                name: "test".to_string(),
                key: "secret".to_string(),
            }]),
        )
        .router()
    }

    #[tokio::test]
    async fn healthz_is_public_and_reports_sync_state() {
        let response = test_user_router()
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["status"], "ok");
        assert_eq!(body["role"], "user");
        assert_eq!(body["sync"]["origin"], "test");
    }

    #[tokio::test]
    async fn protected_user_routes_require_api_key() {
        let response = test_user_router()
            .oneshot(
                Request::builder()
                    .uri("/v1/sync/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn protected_user_routes_accept_configured_api_key() {
        let response = test_user_router()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/v1/areas")
                    .header("authorization", "Bearer secret")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        json!({ "parent": null, "name": "inbox" }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
    }
}
