use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use clap::{Parser, Subcommand, ValueEnum};
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sonar_common::http::ApiClient;
use sonar_common::query::{AreaPredicate, Query, SonarPredicate};
use sonar_common::{
    Area, AreaId, Id, OriginId, Sonar, SonarClosedSubstate, SonarId, SonarOpenSubstate, SonarState,
};

#[derive(Debug)]
struct CliError(String);

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Error for CliError {}

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Command-line client for a sonar server.
///
/// Connection settings resolve flag -> SONAR_* environment -> config file
/// (a TOML file with top-level `url`/`base_url` and `api_key`, found at
/// --config, $SONAR_CONFIG, or $XDG_CONFIG_HOME/sonar/config.toml).
#[derive(Debug, Parser)]
#[command(name = "sonar", version)]
struct Cli {
    /// Server base URL [default: http://127.0.0.1:8080]
    #[arg(long, short = 'u', env = "SONAR_URL", global = true)]
    url: Option<String>,

    /// Bearer token for the server
    #[arg(
        long,
        short = 'k',
        env = "SONAR_API_KEY",
        hide_env_values = true,
        global = true
    )]
    api_key: Option<String>,

    /// Config file path
    #[arg(long, env = "SONAR_CONFIG", global = true)]
    config: Option<PathBuf>,

    /// Print compact JSON instead of human-readable lines
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check the server's health
    Health,
    /// Inspect and drive synchronization with upstreams
    #[command(subcommand)]
    Sync(SyncCommand),
    /// Manage areas
    #[command(subcommand, alias = "area")]
    Areas(AreasCommand),
    /// Manage sonars
    #[command(subcommand, alias = "sonar")]
    Sonars(SonarsCommand),
}

#[derive(Debug, Subcommand)]
enum SyncCommand {
    /// Show sync status
    Status,
    /// Pull a fresh copy of one upstream (or all of them)
    Refresh {
        #[arg(long)]
        origin: Option<OriginId>,
    },
    /// Run origin discovery
    Discover {
        /// Return the cached set instead of reassembling it
        #[arg(long)]
        cached: bool,
    },
}

#[derive(Debug, Subcommand)]
enum AreasCommand {
    /// Create an area
    Create {
        name: String,
        /// Parent area (ORIGIN:HEX)
        #[arg(long)]
        parent: Option<AreaId>,
    },
    /// Fetch one area
    Get {
        /// Area id (ORIGIN:HEX)
        id: AreaId,
    },
    /// List all areas
    List,
    /// Edit one field of an area
    Edit {
        /// Area id (ORIGIN:HEX)
        id: AreaId,
        #[command(subcommand)]
        edit: AreaEditCommand,
    },
}

#[derive(Debug, Subcommand)]
enum AreaEditCommand {
    /// Rename the area
    Name { name: String },
    /// Reparent the area (`none` makes it a root)
    Parent {
        #[arg(value_name = "ORIGIN:HEX|none")]
        parent: String,
    },
}

#[derive(Debug, Subcommand)]
enum SonarsCommand {
    /// Create a sonar
    Create {
        title: String,
        /// Owning area (ORIGIN:HEX)
        #[arg(long, short = 'a')]
        area: AreaId,
        #[arg(long, short = 'd', default_value = "")]
        description: String,
        /// Parent sonar (ORIGIN:HEX)
        #[arg(long)]
        parent: Option<SonarId>,
        /// Show-on timestamp (RFC 3339)
        #[arg(long = "show")]
        show_on: Option<Timestamp>,
        /// Do-on timestamp (RFC 3339)
        #[arg(long = "do")]
        do_on: Option<Timestamp>,
        /// Due-on timestamp (RFC 3339)
        #[arg(long = "due")]
        due_on: Option<Timestamp>,
    },
    /// Fetch one sonar
    Get {
        /// Sonar id (ORIGIN:HEX)
        id: SonarId,
    },
    /// List all sonars
    List,
    /// Edit one field of a sonar
    Edit {
        /// Sonar id (ORIGIN:HEX)
        id: SonarId,
        #[command(subcommand)]
        edit: SonarEditCommand,
    },
}

#[derive(Debug, Subcommand)]
enum SonarEditCommand {
    /// Retitle the sonar
    Title { title: String },
    /// Replace the description
    Description { description: String },
    /// Set or clear the show-on date
    Show {
        #[arg(value_name = "TIMESTAMP|none")]
        value: String,
    },
    /// Set or clear the do-on date
    Do {
        #[arg(value_name = "TIMESTAMP|none")]
        value: String,
    },
    /// Set or clear the due-on date
    Due {
        #[arg(value_name = "TIMESTAMP|none")]
        value: String,
    },
    /// Reparent the sonar (`none` clears)
    Parent {
        #[arg(value_name = "ORIGIN:HEX|none")]
        parent: String,
    },
    /// Move the sonar to another area
    Area { area: AreaId },
    /// Transition the sonar's state
    State { state: StateArg },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum StateArg {
    Active,
    Inactive,
    Complete,
    Incomplete,
    Archived,
}

impl From<StateArg> for SonarState {
    fn from(state: StateArg) -> Self {
        match state {
            StateArg::Active => SonarState::Open(SonarOpenSubstate::Active),
            StateArg::Inactive => SonarState::Open(SonarOpenSubstate::Inactive),
            StateArg::Complete => SonarState::Closed(SonarClosedSubstate::Complete),
            StateArg::Incomplete => SonarState::Closed(SonarClosedSubstate::Incomplete),
            StateArg::Archived => SonarState::Archived,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    url: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Human,
    Json,
}

#[derive(Debug, Serialize)]
struct NewAreaRequest {
    parent: Option<AreaId>,
    name: String,
}

#[derive(Debug, Serialize)]
struct NewSonarRequest {
    area: AreaId,
    parent: Option<SonarId>,
    title: String,
    description: String,
    show_on: Option<Timestamp>,
    do_on: Option<Timestamp>,
    due_on: Option<Timestamp>,
}

#[derive(Debug, Serialize)]
enum AreaEditRequest {
    Name(String),
    Parent(Option<AreaId>),
}

#[derive(Debug, Serialize)]
enum SonarEditRequest {
    Title(String),
    Description(String),
    ShowOn(Option<Timestamp>),
    DoOn(Option<Timestamp>),
    DueOn(Option<Timestamp>),
    Parent(Option<SonarId>),
    Area(AreaId),
    State(SonarState),
}

struct Client {
    api: ApiClient,
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("error: {err}");
        process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let format = if cli.json {
        Format::Json
    } else {
        Format::Human
    };
    let (base_url, api_key) = resolve_connection(cli.url, cli.api_key, cli.config)?;
    let client = Client::new(base_url, api_key);

    match cli.command {
        Command::Health => {
            let value: Value = client.get("/healthz").await?;
            print_value(&value, format)?;
        }
        Command::Sync(command) => run_sync(&client, format, command).await?,
        Command::Areas(command) => run_areas(&client, format, command).await?,
        Command::Sonars(command) => run_sonars(&client, format, command).await?,
    }

    Ok(())
}

/// Fill in whatever the flags/environment (already merged by clap) left unset
/// from the config file, then fall back to defaults.
fn resolve_connection(
    url: Option<String>,
    api_key: Option<String>,
    config: Option<PathBuf>,
) -> Result<(String, Option<String>)> {
    let explicit = config.is_some();
    let config_path = config.or_else(default_config_path);
    let file_config = match config_path {
        Some(path) => load_file_config(&path, explicit)?,
        None => FileConfig::default(),
    };
    let base_url = url
        .or(file_config.url)
        .or(file_config.base_url)
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
    Ok((base_url, api_key.or(file_config.api_key)))
}

fn load_file_config(path: &Path, explicit: bool) -> Result<FileConfig> {
    if !path.exists() {
        if explicit {
            return Err(err(format!("config file not found: {}", path.display())));
        }
        return Ok(FileConfig::default());
    }
    let raw = fs::read_to_string(path)?;
    Ok(toml::from_str(&raw)?)
}

fn default_config_path() -> Option<PathBuf> {
    if let Ok(root) = std::env::var("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(root).join("sonar").join("config.toml"));
    }
    std::env::var("HOME").ok().map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("sonar")
            .join("config.toml")
    })
}

async fn run_sync(client: &Client, format: Format, command: SyncCommand) -> Result<()> {
    match command {
        SyncCommand::Status => {
            let value: Value = client.get("/v1/sync/status").await?;
            print_value(&value, format)?;
        }
        SyncCommand::Refresh { origin } => {
            client
                .post_empty("/v1/sync/refresh", &json!({ "origin": origin }))
                .await?;
            if format == Format::Human {
                println!("refresh requested");
            } else {
                print_value(&json!({ "status": "ok" }), format)?;
            }
        }
        SyncCommand::Discover { cached } => {
            let value: Value = client
                .post("/v1/sync/discover", &json!({ "cached": cached }))
                .await?;
            print_value(&value, format)?;
        }
    }
    Ok(())
}

async fn run_areas(client: &Client, format: Format, command: AreasCommand) -> Result<()> {
    match command {
        AreasCommand::Create { name, parent } => {
            let area: Area = client
                .post("/v1/areas", &NewAreaRequest { parent, name })
                .await?;
            print_area(&area, format)?;
        }
        AreasCommand::Get { id } => {
            let area: Area = client.get(&format!("/v1/areas/{}", id.path())).await?;
            print_area(&area, format)?;
        }
        AreasCommand::List => {
            let query: Query<AreaPredicate> = Query::All;
            let areas: Vec<Area> = client.post("/v1/areas/query", &query).await?;
            print_areas(&areas, format)?;
        }
        AreasCommand::Edit { id, edit } => {
            let edit = match edit {
                AreaEditCommand::Name { name } => AreaEditRequest::Name(name),
                AreaEditCommand::Parent { parent } => {
                    AreaEditRequest::Parent(parse_optional_id(&parent)?)
                }
            };
            let area: Area = client
                .post(&format!("/v1/areas/{}/edit", id.path()), &edit)
                .await?;
            print_area(&area, format)?;
        }
    }
    Ok(())
}

async fn run_sonars(client: &Client, format: Format, command: SonarsCommand) -> Result<()> {
    match command {
        SonarsCommand::Create {
            title,
            area,
            description,
            parent,
            show_on,
            do_on,
            due_on,
        } => {
            let sonar: Sonar = client
                .post(
                    "/v1/sonars",
                    &NewSonarRequest {
                        area,
                        parent,
                        title,
                        description,
                        show_on,
                        do_on,
                        due_on,
                    },
                )
                .await?;
            print_sonar(&sonar, format)?;
        }
        SonarsCommand::Get { id } => {
            let sonar: Sonar = client.get(&format!("/v1/sonars/{}", id.path())).await?;
            print_sonar(&sonar, format)?;
        }
        SonarsCommand::List => {
            let query: Query<SonarPredicate> = Query::All;
            let sonars: Vec<Sonar> = client.post("/v1/sonars/query", &query).await?;
            print_sonars(&sonars, format)?;
        }
        SonarsCommand::Edit { id, edit } => {
            let edit = match edit {
                SonarEditCommand::Title { title } => SonarEditRequest::Title(title),
                SonarEditCommand::Description { description } => {
                    SonarEditRequest::Description(description)
                }
                SonarEditCommand::Show { value } => {
                    SonarEditRequest::ShowOn(parse_optional_timestamp(&value)?)
                }
                SonarEditCommand::Do { value } => {
                    SonarEditRequest::DoOn(parse_optional_timestamp(&value)?)
                }
                SonarEditCommand::Due { value } => {
                    SonarEditRequest::DueOn(parse_optional_timestamp(&value)?)
                }
                SonarEditCommand::Parent { parent } => {
                    SonarEditRequest::Parent(parse_optional_id(&parent)?)
                }
                SonarEditCommand::Area { area } => SonarEditRequest::Area(area),
                SonarEditCommand::State { state } => SonarEditRequest::State(state.into()),
            };
            let sonar: Sonar = client
                .post(&format!("/v1/sonars/{}/edit", id.path()), &edit)
                .await?;
            print_sonar(&sonar, format)?;
        }
    }
    Ok(())
}

impl Client {
    fn new(base_url: String, api_key: Option<String>) -> Self {
        Client {
            api: ApiClient::new(base_url, api_key),
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.send(self.api.get(path)).await
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.send(self.api.post(path).json(body)).await
    }

    async fn post_empty(&self, path: &str, body: &impl Serialize) -> Result<()> {
        let response = self.api.post(path).json(body).send().await?;
        if response.status().is_success() {
            return Ok(());
        }
        Err(http_error(response).await)
    }

    async fn send<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T> {
        let response = request.send().await?;
        if response.status().is_success() {
            return Ok(response.json().await?);
        }
        Err(http_error(response).await)
    }
}

async fn http_error(response: reqwest::Response) -> Box<dyn Error> {
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|value| {
            value
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or(text);
    err(format!("HTTP {status}: {message}"))
}

fn parse_optional_id<K>(raw: &str) -> Result<Option<Id<K>>> {
    if raw == "none" || raw == "null" {
        Ok(None)
    } else {
        Ok(Some(raw.parse()?))
    }
}

fn parse_optional_timestamp(raw: &str) -> Result<Option<Timestamp>> {
    if raw == "none" || raw == "null" {
        Ok(None)
    } else {
        let ts = raw
            .parse::<Timestamp>()
            .map_err(|e| err(format!("invalid timestamp '{raw}': {e}")))?;
        Ok(Some(ts))
    }
}

fn print_value(value: &Value, format: Format) -> Result<()> {
    match format {
        Format::Human => println!("{}", serde_json::to_string_pretty(value)?),
        Format::Json => println!("{}", serde_json::to_string(value)?),
    }
    Ok(())
}

fn print_area(area: &Area, format: Format) -> Result<()> {
    match format {
        Format::Human => println!("{}\t{}", area.id(), area.name()),
        Format::Json => println!("{}", serde_json::to_string(area)?),
    }
    Ok(())
}

fn print_areas(areas: &[Area], format: Format) -> Result<()> {
    match format {
        Format::Human => {
            for area in areas {
                print_area(area, format)?;
            }
        }
        Format::Json => println!("{}", serde_json::to_string(areas)?),
    }
    Ok(())
}

fn print_sonar(sonar: &Sonar, format: Format) -> Result<()> {
    match format {
        Format::Human => println!("{}\t{}\t{}", sonar.id(), sonar.area(), sonar.title()),
        Format::Json => println!("{}", serde_json::to_string(sonar)?),
    }
    Ok(())
}

fn print_sonars(sonars: &[Sonar], format: Format) -> Result<()> {
    match format {
        Format::Human => {
            for sonar in sonars {
                print_sonar(sonar, format)?;
            }
        }
        Format::Json => println!("{}", serde_json::to_string(sonars)?),
    }
    Ok(())
}

fn err<T: Into<String>>(message: T) -> Box<dyn Error> {
    Box::new(CliError(message.into()))
}
