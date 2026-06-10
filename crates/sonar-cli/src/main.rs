use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sonar_common::query::{AreaPredicate, Query, SonarPredicate};
use sonar_common::{
    Area, AreaId, OriginId, Sonar, SonarClosedSubstate, SonarId, SonarOpenSubstate, SonarState,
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

#[derive(Debug)]
struct Cli {
    base_url: String,
    api_key: Option<String>,
    format: Format,
    command: Command,
}

#[derive(Debug, Default, Deserialize)]
struct FileConfig {
    url: Option<String>,
    base_url: Option<String>,
    api_key: Option<String>,
}

#[derive(Debug, Default)]
struct GlobalOptions {
    url: Option<String>,
    api_key: Option<String>,
    config_path: Option<PathBuf>,
    format: Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Human,
    Json,
}

impl Default for Format {
    fn default() -> Self {
        Format::Human
    }
}

#[derive(Debug)]
enum Command {
    Health,
    Sync(SyncCommand),
    Areas(AreasCommand),
    Sonars(SonarsCommand),
}

#[derive(Debug)]
enum SyncCommand {
    Status,
    Refresh { origin: Option<OriginId> },
    Discover { cached: bool },
}

#[derive(Debug)]
enum AreasCommand {
    Create {
        name: String,
        parent: Option<AreaId>,
    },
    Get {
        id: AreaId,
    },
    List,
    Edit {
        id: AreaId,
        edit: AreaEditRequest,
    },
}

#[derive(Debug)]
enum SonarsCommand {
    Create {
        area: AreaId,
        title: String,
        description: String,
        parent: Option<SonarId>,
        show_on: Option<Timestamp>,
        do_on: Option<Timestamp>,
        due_on: Option<Timestamp>,
    },
    Get {
        id: SonarId,
    },
    List,
    Edit {
        id: SonarId,
        edit: SonarEditRequest,
    },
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
    http: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("error: {err}");
        process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = parse_args(env::args().skip(1).collect())?;
    let client = Client::new(cli.base_url, cli.api_key);

    match cli.command {
        Command::Health => {
            let value: Value = client.get("/healthz").await?;
            print_value(&value, cli.format)?;
        }
        Command::Sync(command) => run_sync(&client, cli.format, command).await?,
        Command::Areas(command) => run_areas(&client, cli.format, command).await?,
        Command::Sonars(command) => run_sonars(&client, cli.format, command).await?,
    }

    Ok(())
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
            let area: Area = client.get(&format!("/v1/areas/{}", area_path(&id))).await?;
            print_area(&area, format)?;
        }
        AreasCommand::List => {
            let query: Query<AreaPredicate> = Query::All;
            let areas: Vec<Area> = client.post("/v1/areas/query", &query).await?;
            print_areas(&areas, format)?;
        }
        AreasCommand::Edit { id, edit } => {
            let area: Area = client
                .post(&format!("/v1/areas/{}/edit", area_path(&id)), &edit)
                .await?;
            print_area(&area, format)?;
        }
    }
    Ok(())
}

async fn run_sonars(client: &Client, format: Format, command: SonarsCommand) -> Result<()> {
    match command {
        SonarsCommand::Create {
            area,
            title,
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
            let sonar: Sonar = client
                .get(&format!("/v1/sonars/{}", sonar_path(&id)))
                .await?;
            print_sonar(&sonar, format)?;
        }
        SonarsCommand::List => {
            let query: Query<SonarPredicate> = Query::All;
            let sonars: Vec<Sonar> = client.post("/v1/sonars/query", &query).await?;
            print_sonars(&sonars, format)?;
        }
        SonarsCommand::Edit { id, edit } => {
            let sonar: Sonar = client
                .post(&format!("/v1/sonars/{}/edit", sonar_path(&id)), &edit)
                .await?;
            print_sonar(&sonar, format)?;
        }
    }
    Ok(())
}

impl Client {
    fn new(base_url: String, api_key: Option<String>) -> Self {
        Client {
            http: reqwest::Client::new(),
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.send(self.http.get(self.url(path))).await
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T> {
        self.send(self.http.post(self.url(path)).json(body)).await
    }

    async fn post_empty(&self, path: &str, body: &impl Serialize) -> Result<()> {
        let response = self
            .authenticate(self.http.post(self.url(path)).json(body))
            .send()
            .await?;
        if response.status().is_success() {
            return Ok(());
        }
        Err(http_error(response).await)
    }

    async fn send<T: DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T> {
        let response = self.authenticate(request).send().await?;
        if response.status().is_success() {
            return Ok(response.json().await?);
        }
        Err(http_error(response).await)
    }

    fn authenticate(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.api_key {
            Some(api_key) => request.bearer_auth(api_key),
            None => request,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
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

fn parse_args(mut args: Vec<String>) -> Result<Cli> {
    let mut options = GlobalOptions::default();

    while let Some(flag) = args.first().cloned() {
        match flag.as_str() {
            "--url" | "-u" => {
                args.remove(0);
                options.url = Some(take_arg(&mut args, "--url")?);
            }
            "--api-key" | "-k" => {
                args.remove(0);
                options.api_key = Some(take_arg(&mut args, "--api-key")?);
            }
            "--config" => {
                args.remove(0);
                options.config_path = Some(PathBuf::from(take_arg(&mut args, "--config")?));
            }
            "--json" => {
                args.remove(0);
                options.format = Format::Json;
            }
            "--help" | "-h" => {
                print_usage();
                process::exit(0);
            }
            _ => break,
        }
    }

    let env_config = env::var("SONAR_CONFIG").ok().map(PathBuf::from);
    let config_path = options
        .config_path
        .clone()
        .or_else(|| env_config.clone())
        .or_else(default_config_path);
    let explicit_config = options.config_path.is_some() || env_config.is_some();
    let file_config = match config_path {
        Some(path) => load_file_config(&path, explicit_config)?,
        None => FileConfig::default(),
    };
    let base_url = options
        .url
        .or_else(|| env::var("SONAR_URL").ok())
        .or(file_config.url)
        .or(file_config.base_url)
        .unwrap_or_else(|| "http://127.0.0.1:8080".to_string());
    let api_key = options
        .api_key
        .or_else(|| env::var("SONAR_API_KEY").ok())
        .or(file_config.api_key);
    let command = parse_command(args)?;
    Ok(Cli {
        base_url,
        api_key,
        format: options.format,
        command,
    })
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
    if let Ok(root) = env::var("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(root).join("sonar").join("config.toml"));
    }
    env::var("HOME").ok().map(|home| {
        PathBuf::from(home)
            .join(".config")
            .join("sonar")
            .join("config.toml")
    })
}

fn parse_command(mut args: Vec<String>) -> Result<Command> {
    let command = take_arg(&mut args, "command")?;
    match command.as_str() {
        "health" => {
            ensure_no_args(&args)?;
            Ok(Command::Health)
        }
        "sync" => parse_sync(args).map(Command::Sync),
        "areas" | "area" => parse_areas(args).map(Command::Areas),
        "sonars" | "sonar" => parse_sonars(args).map(Command::Sonars),
        _ => Err(err(format!("unknown command '{command}'"))),
    }
}

fn parse_sync(mut args: Vec<String>) -> Result<SyncCommand> {
    let command = take_arg(&mut args, "sync command")?;
    match command.as_str() {
        "status" => {
            ensure_no_args(&args)?;
            Ok(SyncCommand::Status)
        }
        "refresh" => {
            let mut origin = None;
            while !args.is_empty() {
                match args.remove(0).as_str() {
                    "--origin" => origin = Some(OriginId::new(take_arg(&mut args, "--origin")?)),
                    other => return Err(err(format!("unknown sync refresh argument '{other}'"))),
                }
            }
            Ok(SyncCommand::Refresh { origin })
        }
        "discover" => {
            let mut cached = false;
            while !args.is_empty() {
                match args.remove(0).as_str() {
                    "--cached" => cached = true,
                    other => return Err(err(format!("unknown sync discover argument '{other}'"))),
                }
            }
            Ok(SyncCommand::Discover { cached })
        }
        _ => Err(err(format!("unknown sync command '{command}'"))),
    }
}

fn parse_areas(mut args: Vec<String>) -> Result<AreasCommand> {
    let command = take_arg(&mut args, "areas command")?;
    match command.as_str() {
        "create" => {
            let mut name = None;
            let mut parent = None;
            while !args.is_empty() {
                match args.remove(0).as_str() {
                    "--name" | "-n" => name = Some(take_arg(&mut args, "--name")?),
                    "--parent" => parent = Some(parse_area_id(&take_arg(&mut args, "--parent")?)?),
                    other if name.is_none() => name = Some(other.to_string()),
                    other => return Err(err(format!("unknown areas create argument '{other}'"))),
                }
            }
            Ok(AreasCommand::Create {
                name: name.ok_or_else(|| err("missing area name"))?,
                parent,
            })
        }
        "get" => {
            let id = parse_area_id(&take_arg(&mut args, "area id")?)?;
            ensure_no_args(&args)?;
            Ok(AreasCommand::Get { id })
        }
        "list" => {
            ensure_no_args(&args)?;
            Ok(AreasCommand::List)
        }
        "edit" => {
            let id = parse_area_id(&take_arg(&mut args, "area id")?)?;
            let field = take_arg(&mut args, "area edit field")?;
            let edit = match field.as_str() {
                "name" => AreaEditRequest::Name(take_arg(&mut args, "name")?),
                "parent" => AreaEditRequest::Parent(parse_optional_area_id(&take_arg(
                    &mut args, "parent",
                )?)?),
                _ => return Err(err(format!("unknown area edit field '{field}'"))),
            };
            ensure_no_args(&args)?;
            Ok(AreasCommand::Edit { id, edit })
        }
        _ => Err(err(format!("unknown areas command '{command}'"))),
    }
}

fn parse_sonars(mut args: Vec<String>) -> Result<SonarsCommand> {
    let command = take_arg(&mut args, "sonars command")?;
    match command.as_str() {
        "create" => {
            let mut area = None;
            let mut title = None;
            let mut description = String::new();
            let mut parent = None;
            let mut show_on = None;
            let mut do_on = None;
            let mut due_on = None;
            while !args.is_empty() {
                match args.remove(0).as_str() {
                    "--area" | "-a" => area = Some(parse_area_id(&take_arg(&mut args, "--area")?)?),
                    "--title" | "-t" => title = Some(take_arg(&mut args, "--title")?),
                    "--description" | "-d" => description = take_arg(&mut args, "--description")?,
                    "--parent" => parent = Some(parse_sonar_id(&take_arg(&mut args, "--parent")?)?),
                    "--show" => show_on = Some(parse_timestamp(&take_arg(&mut args, "--show")?)?),
                    "--do" => do_on = Some(parse_timestamp(&take_arg(&mut args, "--do")?)?),
                    "--due" => due_on = Some(parse_timestamp(&take_arg(&mut args, "--due")?)?),
                    other if title.is_none() => title = Some(other.to_string()),
                    other => return Err(err(format!("unknown sonars create argument '{other}'"))),
                }
            }
            Ok(SonarsCommand::Create {
                area: area.ok_or_else(|| err("missing --area"))?,
                title: title.ok_or_else(|| err("missing --title"))?,
                description,
                parent,
                show_on,
                do_on,
                due_on,
            })
        }
        "get" => {
            let id = parse_sonar_id(&take_arg(&mut args, "sonar id")?)?;
            ensure_no_args(&args)?;
            Ok(SonarsCommand::Get { id })
        }
        "list" => {
            ensure_no_args(&args)?;
            Ok(SonarsCommand::List)
        }
        "edit" => {
            let id = parse_sonar_id(&take_arg(&mut args, "sonar id")?)?;
            let field = take_arg(&mut args, "sonar edit field")?;
            let edit = match field.as_str() {
                "title" => SonarEditRequest::Title(take_arg(&mut args, "title")?),
                "description" => SonarEditRequest::Description(take_arg(&mut args, "description")?),
                "show" => SonarEditRequest::ShowOn(parse_optional_timestamp(&take_arg(
                    &mut args, "show",
                )?)?),
                "do" => {
                    SonarEditRequest::DoOn(parse_optional_timestamp(&take_arg(&mut args, "do")?)?)
                }
                "due" => {
                    SonarEditRequest::DueOn(parse_optional_timestamp(&take_arg(&mut args, "due")?)?)
                }
                "parent" => SonarEditRequest::Parent(parse_optional_sonar_id(&take_arg(
                    &mut args, "parent",
                )?)?),
                "area" => SonarEditRequest::Area(parse_area_id(&take_arg(&mut args, "area")?)?),
                "state" => SonarEditRequest::State(parse_state(&take_arg(&mut args, "state")?)?),
                _ => return Err(err(format!("unknown sonar edit field '{field}'"))),
            };
            ensure_no_args(&args)?;
            Ok(SonarsCommand::Edit { id, edit })
        }
        _ => Err(err(format!("unknown sonars command '{command}'"))),
    }
}

fn parse_area_id(raw: &str) -> Result<AreaId> {
    let (origin, inner) = parse_id_parts(raw)?;
    Ok(AreaId {
        origin: OriginId::new(origin),
        inner,
    })
}

fn parse_sonar_id(raw: &str) -> Result<SonarId> {
    let (origin, inner) = parse_id_parts(raw)?;
    Ok(SonarId {
        origin: OriginId::new(origin),
        inner,
    })
}

fn parse_optional_area_id(raw: &str) -> Result<Option<AreaId>> {
    if raw == "none" || raw == "null" {
        Ok(None)
    } else {
        parse_area_id(raw).map(Some)
    }
}

fn parse_optional_sonar_id(raw: &str) -> Result<Option<SonarId>> {
    if raw == "none" || raw == "null" {
        Ok(None)
    } else {
        parse_sonar_id(raw).map(Some)
    }
}

fn parse_id_parts(raw: &str) -> Result<(String, u64)> {
    let Some((origin, inner)) = raw.split_once(':').or_else(|| raw.split_once('/')) else {
        return Err(err(format!("id '{raw}' must look like origin:inner")));
    };
    if origin.is_empty() {
        return Err(err("id origin cannot be empty"));
    }
    let inner = inner.strip_prefix("0x").unwrap_or(inner);
    Ok((origin.to_string(), u64::from_str_radix(inner, 16)?))
}

fn parse_timestamp(raw: &str) -> Result<Timestamp> {
    raw.parse::<Timestamp>()
        .map_err(|e| err(format!("invalid timestamp '{raw}': {e}")))
}

fn parse_optional_timestamp(raw: &str) -> Result<Option<Timestamp>> {
    if raw == "none" || raw == "null" {
        Ok(None)
    } else {
        parse_timestamp(raw).map(Some)
    }
}

fn parse_state(raw: &str) -> Result<SonarState> {
    match raw {
        "active" => Ok(SonarState::Open(SonarOpenSubstate::Active)),
        "inactive" => Ok(SonarState::Open(SonarOpenSubstate::Inactive)),
        "complete" => Ok(SonarState::Closed(SonarClosedSubstate::Complete)),
        "incomplete" => Ok(SonarState::Closed(SonarClosedSubstate::Incomplete)),
        "archived" => Ok(SonarState::Archived),
        _ => Err(err(format!(
            "unknown state '{raw}', expected active|inactive|complete|incomplete|archived"
        ))),
    }
}

fn take_arg(args: &mut Vec<String>, name: &str) -> Result<String> {
    if args.is_empty() {
        Err(err(format!("missing {name}")))
    } else {
        Ok(args.remove(0))
    }
}

fn ensure_no_args(args: &[String]) -> Result<()> {
    if args.is_empty() {
        Ok(())
    } else {
        Err(err(format!("unexpected argument '{}'", args[0])))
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
        Format::Human => println!("{}\t{}", format_area_id(area.id()), area.name()),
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
        Format::Human => println!(
            "{}\t{}\t{}",
            format_sonar_id(sonar.id()),
            format_area_id(sonar.area()),
            sonar.title()
        ),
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

fn format_area_id(id: &AreaId) -> String {
    format!("{}:{:016x}", id.origin.as_str(), id.inner)
}

fn format_sonar_id(id: &SonarId) -> String {
    format!("{}:{:016x}", id.origin.as_str(), id.inner)
}

fn area_path(id: &AreaId) -> String {
    format!("{}/{:016x}", id.origin.as_str(), id.inner)
}

fn sonar_path(id: &SonarId) -> String {
    format!("{}/{:016x}", id.origin.as_str(), id.inner)
}

fn print_usage() {
    println!(
        "\
Usage: sonar [--url URL] [--api-key KEY] [--json] <command>

Global options:
  --url URL
  --api-key KEY
  --config PATH
  --json

Commands:
  health
  sync status
  sync refresh [--origin ORIGIN]
  sync discover [--cached]
  areas create <NAME> [--parent ORIGIN:HEX_ID]
  areas get ORIGIN:HEX_ID
  areas list
  areas edit ORIGIN:HEX_ID name <NAME>
  areas edit ORIGIN:HEX_ID parent <ORIGIN:HEX_ID|none>
  sonars create --area ORIGIN:HEX_ID --title TITLE [--description TEXT]
  sonars get ORIGIN:HEX_ID
  sonars list
  sonars edit ORIGIN:HEX_ID title <TITLE>
  sonars edit ORIGIN:HEX_ID description <TEXT>
  sonars edit ORIGIN:HEX_ID state <active|inactive|complete|incomplete|archived>
  sonars edit ORIGIN:HEX_ID area <ORIGIN:HEX_ID>
  sonars edit ORIGIN:HEX_ID parent <ORIGIN:HEX_ID|none>
  sonars edit ORIGIN:HEX_ID show|do|due <TIMESTAMP|none>

Environment:
  SONAR_URL
  SONAR_API_KEY
  SONAR_CONFIG

Config:
  TOML file with top-level url/base_url and api_key.
  Resolution is CLI flag -> SONAR_* environment -> config file.
  Config path is --config -> SONAR_CONFIG -> $XDG_CONFIG_HOME/sonar/config.toml
  or ~/.config/sonar/config.toml."
    );
}

fn err<T: Into<String>>(message: T) -> Box<dyn Error> {
    Box::new(CliError(message.into()))
}
