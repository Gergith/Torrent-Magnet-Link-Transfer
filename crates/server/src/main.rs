//! Torrent Link Relay's server for computers without a desktop. `run` does the work
//! in the background; the other commands talk to it.

#[cfg(unix)]
mod client;
#[cfg(unix)]
mod control;
#[cfg(unix)]
mod daemon;

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Receives magnet links and .torrent files from a Torrent Link Relay client")]
struct Cli {
    /// Where the pairing and the list are kept
    #[arg(long, env = "TORRENT_LINK_RELAY_DATA", global = true, default_value_os_t = default_data())]
    data: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Receive links until stopped
    Run(RunArgs),
    /// Show a code to type on the client
    Pair,
    /// Show what this server is doing
    Status,
    /// Show the links that have arrived
    List,
    /// Remove links from the list, on the client too
    Remove {
        /// Numbers from `list`
        #[arg(required_unless_present = "opened")]
        numbers: Vec<usize>,
        /// Remove every link that was opened
        #[arg(long)]
        opened: bool,
    },
    /// Open a link again
    Retry {
        /// Number from `list`
        number: usize,
    },
    /// Forget a client
    Unpair {
        /// Its name, as shown by `status`
        name: String,
    },
}

#[derive(Args)]
struct RunArgs {
    /// Leave links in a folder that the torrent app watches
    #[arg(long, env = "TORRENT_LINK_RELAY_WATCH_FOLDER", conflicts_with = "command")]
    watch_folder: Option<PathBuf>,
    /// Run this program with each link, such as "qbittorrent-nox"
    #[arg(long, env = "TORRENT_LINK_RELAY_COMMAND", required_unless_present = "watch_folder")]
    command: Option<String>,
    /// Name shown on the client
    #[arg(long, env = "TORRENT_LINK_RELAY_NAME")]
    name: Option<String>,
    /// Also keep a copy of each .torrent file here
    #[arg(long, env = "TORRENT_LINK_RELAY_SAVE_FOLDER")]
    save_folder: Option<PathBuf>,
    #[arg(long, env = "TORRENT_LINK_RELAY_PORT", default_value_t = linkrelay_core::engine::DEFAULT_PORT)]
    port: u16,
}

fn default_data() -> PathBuf {
    let absolute = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|h| h.join(".local/share")))
        .unwrap_or_else(|| "/var/lib".into())
        .join("torrent-link-relay-server")
}

#[cfg(unix)]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,mdns_sd=error")).init();
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Run(args) => daemon::run(&cli.data, args).await,
        command => client::run(&cli.data, command).await,
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn main() {
    let _ = Cli::parse();
    eprintln!("The server version runs on Linux and macOS. On Windows, use the Torrent Link Relay app.");
    std::process::exit(1);
}
