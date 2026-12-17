use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "peerdeck-cli", version, about = "Peerdeck curator and client CLI")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum KeyRole {
    Root,
    Curator,
    Dht,
}

impl KeyRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            KeyRole::Root => "root",
            KeyRole::Curator => "curator",
            KeyRole::Dht => "dht",
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    Keygen(KeygenArgs),
    Source {
        #[command(subcommand)]
        command: SourceCommands,
    },
    Pack(PackArgs),
    Sign(SignArgs),
    Revoke(RevokeArgs),
    Catalog {
        #[command(subcommand)]
        command: CatalogCommands,
    },
    PublishDht(PublishDhtArgs),
    Verify(VerifyArgs),
    Serve(ServeArgs),
    Seed(SeedArgs),
    Client {
        #[command(subcommand)]
        command: ClientCommands,
    },
}

#[derive(Debug, Args)]
pub struct KeygenArgs {
    #[arg(long)]
    pub id: String,
    #[arg(long, value_enum)]
    pub role: KeyRole,
    #[arg(long)]
    pub out: PathBuf,
    #[arg(long)]
    pub label: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum SourceCommands {
    Init(SourceInitArgs),
}

#[derive(Debug, Args)]
pub struct SourceInitArgs {
    #[arg(long)]
    pub dir: PathBuf,
    #[arg(long)]
    pub id: String,
    #[arg(long)]
    pub name: String,
    #[arg(long)]
    pub description: String,
    #[arg(long)]
    pub quorum: usize,
    #[arg(long)]
    pub root_key: PathBuf,
    #[arg(long, value_delimiter = ',', num_args = 1..)]
    pub curator_keys: Vec<PathBuf>,
    #[arg(long = "mirror")]
    pub mirrors: Vec<String>,
    #[arg(long)]
    pub dht_key: Option<PathBuf>,
    #[arg(long, default_value_t = 365)]
    pub valid_days: i64,
}

#[derive(Debug, Args)]
pub struct PackArgs {
    #[arg(long)]
    pub input: PathBuf,
    #[arg(long)]
    pub out_source: PathBuf,
    #[arg(long)]
    pub game_id: String,
    #[arg(long)]
    pub title: String,
    #[arg(long)]
    pub version: String,
    #[arg(long)]
    pub platform: String,
    #[arg(long)]
    pub executable: String,
    #[arg(long, default_value = "")]
    pub summary: String,
    #[arg(long, value_delimiter = ',')]
    pub genres: Vec<String>,
    #[arg(long, default_value = "MIT")]
    pub license: String,
    #[arg(long = "web-seed")]
    pub web_seeds: Vec<String>,
    #[arg(long = "critical-file")]
    pub critical_files: Vec<String>,
    #[arg(long, default_value = ".")]
    pub working_dir: String,
    #[arg(long)]
    pub cover_url: Option<String>,
}

#[derive(Debug, Args)]
pub struct SignArgs {
    #[arg(long)]
    pub manifest: PathBuf,
    #[arg(long)]
    pub curator_key: PathBuf,
    #[arg(long, default_value = "manual-review")]
    pub tool: String,
    #[arg(long)]
    pub tool_version: Option<String>,
    #[arg(long, default_value = "clean")]
    pub result: String,
    #[arg(long)]
    pub notes: Option<String>,
}

#[derive(Debug, Args)]
pub struct RevokeArgs {
    #[arg(long)]
    pub source_dir: PathBuf,
    #[arg(long)]
    pub game_id: String,
    #[arg(long)]
    pub version: String,
    #[arg(long)]
    pub platform: String,
    #[arg(long)]
    pub reason: String,
    #[arg(long)]
    pub curator_key: PathBuf,
    #[arg(long, default_value_t = 30)]
    pub valid_days: i64,
}

#[derive(Debug, Subcommand)]
pub enum CatalogCommands {
    Build(CatalogBuildArgs),
}

#[derive(Debug, Args)]
pub struct CatalogBuildArgs {
    #[arg(long)]
    pub source_dir: PathBuf,
    #[arg(long)]
    pub curator_key: PathBuf,
    #[arg(long)]
    pub out_bundle_torrent: Option<PathBuf>,
    #[arg(long, default_value_t = 30)]
    pub valid_days: i64,
}

#[derive(Debug, Args)]
pub struct PublishDhtArgs {
    #[arg(long)]
    pub source_dir: PathBuf,
    #[arg(long)]
    pub dht_key: PathBuf,
    #[arg(long)]
    pub bundle_infohash: String,
    #[arg(long = "bootstrap")]
    pub bootstrap: Vec<String>,
}

#[derive(Debug, Args)]
pub struct VerifyArgs {
    #[arg(long)]
    pub source_dir: PathBuf,
}

#[derive(Debug, Args)]
pub struct ServeArgs {
    #[arg(long)]
    pub source_dir: PathBuf,
    #[arg(long, default_value_t = 8080)]
    pub port: u16,
    #[arg(long, default_value = "127.0.0.1")]
    pub bind: String,
}

#[derive(Debug, Args)]
pub struct SeedArgs {
    #[arg(long)]
    pub torrent: PathBuf,
    #[arg(long)]
    pub data_dir: PathBuf,
    #[arg(long, default_value_t = 6881)]
    pub port: u16,
}

#[derive(Debug, Subcommand)]
pub enum ClientCommands {
    Sync(ClientSyncArgs),
    Search(ClientSearchArgs),
    Download(ClientDownloadArgs),
    Launch(ClientLaunchArgs),
}

#[derive(Debug, Args)]
pub struct ClientSyncArgs {
    #[arg(long)]
    pub db: PathBuf,
    #[arg(long)]
    pub cache_dir: PathBuf,
    #[arg(long = "mirror")]
    pub mirrors: Vec<String>,
    #[arg(long)]
    pub dht_pubkey: Option<String>,
    #[arg(long = "peer")]
    pub peers: Vec<String>,
    #[arg(long, default_value_t = false)]
    pub prefer_dht: bool,
}

#[derive(Debug, Args)]
pub struct ClientSearchArgs {
    #[arg(long)]
    pub db: PathBuf,
    #[arg(long)]
    pub query: Option<String>,
}

#[derive(Debug, Args)]
pub struct ClientDownloadArgs {
    #[arg(long)]
    pub db: PathBuf,
    #[arg(long)]
    pub source_id: String,
    #[arg(long)]
    pub game_id: String,
    #[arg(long)]
    pub version: String,
    #[arg(long)]
    pub install_dir: PathBuf,
    #[arg(long = "peer")]
    pub peers: Vec<String>,
}

#[derive(Debug, Args)]
pub struct ClientLaunchArgs {
    #[arg(long)]
    pub db: PathBuf,
    #[arg(long)]
    pub source_id: String,
    #[arg(long)]
    pub game_id: String,
}
