use std::path::PathBuf;

use clap::{Parser, Subcommand};
use cone_proto::v1::{FanMode, SetModeRequest};

#[derive(Debug, Parser)]
#[command(about = "Interact with the Corsair ONE Pro cooling controller")]
pub struct Args {
    #[arg(long, global = true, default_value = "/run/cone/control.sock")]
    pub socket: PathBuf,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    Status(StatusArgs),
    Events(StreamArgs),
    Apply(ApplyArgs),
}

#[derive(Debug, clap::Args)]
pub struct StatusArgs {
    #[command(flatten)]
    pub output: OutputArgs,
}

#[derive(Debug, clap::Args)]
pub struct StreamArgs {
    #[arg(long)]
    pub watch: bool,
    #[command(flatten)]
    pub output: OutputArgs,
}

#[derive(Debug, Clone, clap::Args)]
pub struct ApplyArgs {
    #[arg(long, value_enum, default_value = "adaptive")]
    pub mode: Mode,
    #[command(flatten)]
    pub output: OutputArgs,
}

#[derive(Clone, Debug, clap::Args)]
pub struct OutputArgs {
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, clap::ValueEnum)]
pub enum OutputFormat {
    #[default]
    Text,
    Json,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum Mode {
    Fixed,
    Adaptive,
}

impl From<&ApplyArgs> for SetModeRequest {
    fn from(args: &ApplyArgs) -> Self {
        Self {
            mode: FanMode::from(args.mode).into(),
        }
    }
}

impl From<Mode> for FanMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Fixed => Self::Fixed,
            Mode::Adaptive => Self::Adaptive,
        }
    }
}
