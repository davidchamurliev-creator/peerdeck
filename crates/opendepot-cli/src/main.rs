mod cli;
mod client;
mod curator;
mod fs_util;
mod keys;
mod seed;
mod serve;

use anyhow::Result;
use clap::Parser;
use tracing_subscriber::EnvFilter;

use crate::cli::{CatalogCommands, Cli, ClientCommands, Commands, SourceCommands};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();

    match cli.command {
        Commands::Keygen(args) => curator::cmd_keygen(args),
        Commands::Source { command } => match command {
            SourceCommands::Init(args) => curator::cmd_source_init(args),
        },
        Commands::Pack(args) => curator::cmd_pack(args).await,
        Commands::Sign(args) => curator::cmd_sign(args),
        Commands::Revoke(args) => curator::cmd_revoke(args),
        Commands::Catalog { command } => match command {
            CatalogCommands::Build(args) => curator::cmd_catalog_build(args).await,
        },
        Commands::PublishDht(args) => curator::cmd_publish_dht(args).await,
        Commands::Verify(args) => curator::cmd_verify(args),
        Commands::Serve(args) => serve::run_mirror_server(args.source_dir, &args.bind, args.port).await,
        Commands::Seed(args) => seed::cmd_seed(args).await,
        Commands::Client { command } => match command {
            ClientCommands::Sync(args) => client::cmd_client_sync(args).await,
            ClientCommands::Search(args) => client::cmd_client_search(args),
            ClientCommands::Download(args) => client::cmd_client_download(args).await,
            ClientCommands::Launch(args) => client::cmd_client_launch(args).await,
        },
    }
}
