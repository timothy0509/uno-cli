use crate::{deck, net, tui};
use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use std::net::SocketAddr;

#[derive(Debug, Parser)]
#[command(name = "uno", version, about = "Play UNO Show 'Em No Mercy in your terminal")]
pub struct Args {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Start a local game against bots
    Single {
        /// Number of bot players
        #[arg(long, default_value_t = 3)]
        bots: usize,

        /// RNG seed (for deterministic runs)
        #[arg(long)]
        seed: Option<u64>,

        #[arg(long, value_enum, default_value = "normal")]
        difficulty: Difficulty,

        /// Optional deck configuration (TOML). Disabled by default.
        #[arg(long)]
        deck: Option<std::path::PathBuf>,
    },

    /// Host a LAN lobby (authoritative server)
    Host {
        #[arg(long, default_value = "0.0.0.0:4242")]
        bind: SocketAddr,

        #[arg(long, default_value = "Host")]
        name: String,

        #[arg(long, default_value_t = 6)]
        max_players: usize,

        /// Fill remaining seats with bots once started
        #[arg(long, default_value_t = 0)]
        bots: usize,

        /// RNG seed (for deterministic shuffles)
        #[arg(long)]
        seed: Option<u64>,

        /// Optional deck configuration (TOML). Disabled by default.
        #[arg(long)]
        deck: Option<std::path::PathBuf>,
    },

    /// Join a LAN lobby
    Join {
        addr: SocketAddr,

        #[arg(long, default_value = "Player")]
        name: String,
    },

    /// Print the active deck composition
    Deck {
        /// Optional deck configuration (TOML). Disabled by default.
        #[arg(long)]
        deck: Option<std::path::PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Difficulty {
    Easy,
    Normal,
    Hard,
}

pub async fn run(args: Args) -> Result<()> {
    match args.command {
        Command::Single {
            bots,
            seed,
            difficulty,
            deck: deck_path,
        } => {
            let deck_cfg = deck::load_optional_deck(deck_path.as_deref())?;
            tui::run_singleplayer(bots, seed, difficulty, deck_cfg).context("run singleplayer")
        }
        Command::Host {
            bind,
            name,
            max_players,
            bots,
            seed,
            deck: deck_path,
        } => {
            let deck_cfg = deck::load_optional_deck(deck_path.as_deref())?;
            net::host(bind, name, max_players, bots, seed, deck_cfg)
                .await
                .context("host")
        }
        Command::Join { addr, name } => net::join(addr, name).await.context("join"),
        Command::Deck { deck: deck_path } => {
            let deck_cfg = deck::load_optional_deck(deck_path.as_deref())?;
            println!("{}", deck_cfg.describe());
            Ok(())
        }
    }
}
