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

#[derive(Clone, Copy, Debug, Eq, PartialEq, clap::ValueEnum)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status_with_socket_and_json_format() {
        let args = Args::try_parse_from([
            "cone",
            "status",
            "--socket",
            "/tmp/cone-test.sock",
            "--format",
            "json",
        ])
        .unwrap();

        assert_eq!(args.socket, PathBuf::from("/tmp/cone-test.sock"));
        match args.command {
            Command::Status(args) => assert_eq!(args.output.format, OutputFormat::Json),
            _ => panic!("expected status command"),
        }
    }

    #[test]
    fn parses_event_watch_and_output_format() {
        let args = Args::try_parse_from(["cone", "events", "--watch", "--format", "json"]).unwrap();

        match args.command {
            Command::Events(args) => {
                assert!(args.watch);
                assert_eq!(args.output.format, OutputFormat::Json);
            }
            _ => panic!("expected events command"),
        }
    }

    #[test]
    fn apply_defaults_to_adaptive_text_output() {
        let args = Args::try_parse_from(["cone", "apply"]).unwrap();

        assert_eq!(args.socket, PathBuf::from("/run/cone/control.sock"));
        match args.command {
            Command::Apply(args) => {
                assert_eq!(args.mode, Mode::Adaptive);
                assert_eq!(args.output.format, OutputFormat::Text);
                assert_eq!(FanMode::from(args.mode), FanMode::Adaptive);
            }
            _ => panic!("expected apply command"),
        }
    }

    #[test]
    fn parses_fixed_mode() {
        let args = Args::try_parse_from(["cone", "apply", "--mode", "fixed"]).unwrap();

        match args.command {
            Command::Apply(args) => assert_eq!(FanMode::from(args.mode), FanMode::Fixed),
            _ => panic!("expected apply command"),
        }
    }

    #[rstest::rstest]
    #[case(&["cone", "apply", "--mode", "unknown"])]
    #[case(&["cone", "status", "--format", "yaml"])]
    #[case(&["cone"])]
    fn rejects_invalid_arguments(#[case] arguments: &[&str]) {
        assert!(Args::try_parse_from(arguments).is_err());
    }
}
