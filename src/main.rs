use std::{fmt::Display, process::ExitCode, sync::Arc};

use clap::Parser;
use cmd::Cmd;
use config::read_config;
use metadata::FilePath;
use pgp::PgpKeyStore;

use crate::error::Result;

mod apt_auth;
mod cmd;
mod config;
mod context;
mod downloader;
mod error;
mod metadata;
mod mirror;
mod pgp;
mod progress;
mod prune;
mod step;
mod verifier;
mod verify;

#[tokio::main]
async fn main() -> ExitCode {
    let cli_opts = Arc::new(CliOpts::parse());

    match run_command(cli_opts).await {
        Ok(v) => v,
        Err(e) => {
            println!("FATAL: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run_command(cli_opts: Arc<CliOpts>) -> Result<ExitCode> {
    let opts = read_config(&cli_opts.config).await?;
    let pgp_key_store = Arc::new(PgpKeyStore::try_from(cli_opts.as_ref())?);
    let apt_auth = apt_auth::read_auth(&cli_opts).await?;

    cli_opts
        .command()
        .execute(opts, cli_opts, pgp_key_store, apt_auth)
        .await
}

#[derive(Parser)]
#[command(author, version, about)]
struct CliOpts {
    #[arg(
        short,
        long,
        env,
        value_name = "CONFIG_FILE",
        default_value = "/etc/apt/mirror.list",
        help = "The path to the config file containing the mirror options"
    )]
    config: FilePath,

    #[arg(
        short,
        long,
        env,
        value_name = "OUTPUT",
        help = "The directory where the mirrors will be downloaded into"
    )]
    output: FilePath,

    #[arg(
        short,
        long,
        env,
        value_name = "DL_THREADS",
        default_value_t = 8_u8,
        help = "The maximum number of concurrent downloading tasks"
    )]
    dl_threads: u8,

    #[arg(
        short,
        long,
        env,
        value_name = "PGP_KEY_PATH",
        help = "Path to folder where PGP public keys reside. All valid keys will be used in signature verification where applicable"
    )]
    pgp_key_path: Option<FilePath>,

    #[arg(
        short,
        long,
        env,
        value_name = "APT_AUTH_PATH",
        help = "Path to the folder where apt auth configs reside. All valid conf-files will be taken into account."
    )]
    apt_auth_path: Option<FilePath>,

    #[arg(
        short,
        long,
        env,
        value_name = "FORCE",
        help = "Ignore current release file and package files and assume all metadata is stale"
    )]
    force: bool,

    #[command(subcommand)]
    command: Option<Cmd>,
}

impl CliOpts {
    pub fn command(&self) -> Cmd {
        self.command.unwrap_or_default()
    }
}

fn now() -> String {
    jiff::Timestamp::now().to_string()
}

fn log<M: Display>(msg: M) {
    println!("{} {msg}", now());
}
