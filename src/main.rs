mod config;
mod iso;
mod pad;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "rustps2", about = "Emulador de PS2 nativo para Linux (MVP)")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Identifica um jogo a partir de um .iso ou .zip contendo um .iso
    Info { path: String },
    /// Lista controles conectados
    Pad(pad::PadArgs),
    /// Inicia o jogo (MVP: identifica a ISO e lê o controle)
    Run { path: String },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Info { path } => {
            let info = iso::inspect(&path)?;
            println!("{info}");
        }
        Commands::Pad(args) => pad::run(args)?,
        Commands::Run { path } => {
            let cfg = config::load()?;
            let info = iso::inspect(&path)?;
            println!("{info}");
            println!("BIOS configurada: {}", cfg.emulator.bios);
            pad::run(pad::PadArgs {
                command: pad::PadCommand::Test { device: None },
            })?;
        }
    }
    Ok(())
}
