use anyhow::Context;
use clap::{Parser, Subcommand};
use std::error::Error;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use tokio_stream::StreamExt;
use tonic::Request;
use tonic::transport::{Channel, Endpoint};

use cone_proto::v1::controller_client::ControllerClient;
use cone_proto::v1::{FanMode, GetStatusRequest, SetModeRequest, StreamEventsRequest};

const DEFAULT_SOCKET: &str = "/run/cone/control.sock";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Parser)]
#[command(about = "Inspect and control the Cone cooling daemon")]
struct Args {
    #[arg(long, global = true, default_value = DEFAULT_SOCKET)]
    socket: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Status(StatusArgs),
    Events(StreamArgs),
    Apply(ApplyArgs),
}

#[derive(Debug, clap::Args)]
struct StatusArgs {
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct StreamArgs {
    #[arg(long)]
    watch: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
struct ApplyArgs {
    #[arg(long, value_enum, default_value = "adaptive")]
    mode: Mode,

    #[arg(long)]
    json: bool,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum Mode {
    Fixed,
    Adaptive,
}

impl From<Mode> for FanMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Fixed => Self::Fixed,
            Mode::Adaptive => Self::Adaptive,
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    match execute(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

async fn connect(path: &Path) -> Result<Channel, Box<dyn Error + Send + Sync>> {
    let path = path.to_str().ok_or("Unix socket path is not valid UTF-8")?;
    let uri = format!("unix://{path}");

    Endpoint::from_shared(uri)?
        .connect_timeout(CONNECT_TIMEOUT)
        .connect()
        .await
        .map_err(Into::into)
}

async fn execute(args: Args) -> anyhow::Result<()> {
    let channel = connect(&args.socket)
        .await
        .map_err(|error| anyhow::anyhow!(error))
        .with_context(|| format!("connect to {}", args.socket.display()))?;

    let client = ControllerClient::new(channel);

    match args.command {
        Command::Status(args) => {
            let response = unary(
                client.clone(),
                GetStatusRequest {},
                REQUEST_TIMEOUT,
                |mut client, request| async move { client.get_status(request).await },
            )
            .await?
            .into_inner();
            if args.json {
                println!("{}", serde_json::to_string(&response)?);
            } else {
                print_status(&response);
            }
        }
        Command::Apply(args) => set_mode(client, args).await?,
        Command::Events(args) => events(client, args).await?,
    }
    Ok(())
}

async fn unary<T, R, F, Fut>(
    client: ControllerClient<Channel>,
    message: T,
    duration: Duration,
    call: F,
) -> Result<tonic::Response<R>, tonic::Status>
where
    F: FnOnce(ControllerClient<Channel>, Request<T>) -> Fut,
    Fut: Future<Output = Result<tonic::Response<R>, tonic::Status>>,
{
    let mut request = Request::new(message);
    request.set_timeout(duration);
    call(client, request).await
}

async fn set_mode(client: ControllerClient<Channel>, args: ApplyArgs) -> anyhow::Result<()> {
    let response = unary(
        client,
        SetModeRequest {
            mode: FanMode::from(args.mode).into(),
        },
        REQUEST_TIMEOUT,
        |mut client, request| async move { client.set_mode(request).await },
    )
    .await?
    .into_inner();
    if args.json {
        println!("{}", serde_json::to_string(&response)?);
    } else {
        println!("mode: {:?}", response.mode());
        if let Some(duty) = response.duty {
            println!("hardware: {:?} {}%", response.mode(), duty);
        }
    }
    Ok(())
}

async fn events(mut client: ControllerClient<Channel>, output: StreamArgs) -> anyhow::Result<()> {
    let mut stream = client
        .stream_events(StreamEventsRequest {})
        .await?
        .into_inner();
    while let Some(event) = stream.next().await {
        let event = event?;
        if output.json {
            println!("{}", serde_json::to_string(&event)?);
        } else {
            print_event(&event);
        }

        if !output.watch {
            break;
        }
    }
    Ok(())
}

fn print_status(status: &cone_proto::v1::GetStatusResponse) {
    println!("controller: {:?}", status.controller());
    println!("mode: {:?}", status.mode());
    println!("device: {:?}", status.device());
    if let Some(duty) = status.duty {
        println!("applied duty: {}%", duty);
    }
    if let Some(error) = &status.error {
        println!("error: {}: {}", error.kind, error.message);
    }

    if let Some(chassis) = status.chassis.as_ref() {
        println!("chassis fan: {} RPM", chassis.fan);
    }

    if let Some(cpu) = status.cpu.as_ref() {
        println!("cpu coolant: {:.2} C", cpu.coolant);
        println!("cpu pump: {} RPM", cpu.pump);
    }

    if let Some(gpu) = status.gpu.as_ref() {
        println!("gpu coolant: {:.2} C", gpu.coolant);
        println!("gpu pump: {} RPM", gpu.pump);
    }

    let uptime = status.started.as_ref().and_then(|started| {
        u64::try_from(started.seconds)
            .ok()
            .and_then(|seconds| {
                std::time::Duration::from_secs(seconds)
                    .checked_add(std::time::Duration::from_nanos(started.nanos.max(0) as u64))
            })
            .and_then(|timestamp| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|now| now.saturating_sub(timestamp))
            })
    });

    println!(
        "uptime: {}",
        uptime.map_or_else(
            || "unknown".into(),
            |uptime| format!("{:.1}s", uptime.as_secs_f64())
        )
    );
}

fn print_event(event: &cone_proto::v1::ControllerEvent) {
    if let Some(duty) = event.duty {
        println!("applied duty: {}%", duty);
    }

    if let Some(chassis) = event.chassis.as_ref() {
        println!("chassis fan: {} RPM", chassis.fan);
    }

    if let Some(cpu) = event.cpu.as_ref() {
        println!("cpu coolant: {:.2} C", cpu.coolant);
        println!("cpu pump: {} RPM", cpu.pump);
    }

    if let Some(gpu) = event.gpu.as_ref() {
        println!("gpu coolant: {:.2} C", gpu.coolant);
        println!("gpu pump: {} RPM", gpu.pump);
    }

    if let Some(error) = &event.error {
        println!("error: {}: {}", error.kind, error.message);
    }
}
