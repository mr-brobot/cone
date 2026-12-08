use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::Context;
use clap::Parser;
use cone_proto::{
    transport::{AuthenticatedUnixStream, bind_socket},
    v1::{ControllerState, controller_server::ControllerServer},
};
use coned::{
    service::ControllerService,
    worker::{Publisher, spawn_real},
};
#[cfg(feature = "systemd")]
use sd_notify::NotifyState;
use tokio::{
    signal::unix::{SignalKind, signal},
    time::timeout,
};
use tonic::transport::Server;
use tracing_subscriber::EnvFilter;
#[cfg(feature = "systemd")]
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Parser)]
#[command(about = "Corsair ONE Pro a200 AIO cooling control daemon")]
struct Args {
    #[arg(long, default_value = "/run/cone/control.sock")]
    socket: PathBuf,
    #[arg(long, default_value = "cone")]
    group: String,
}

struct SocketGuard(PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %self.0.display(), %error, "failed to remove control socket");
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_logging()?;
    let args = Args::parse();

    #[cfg(feature = "systemd")]
    notify(&[NotifyState::Status("starting cooling controller")]);

    let listener = bind_socket(&args.socket).context("bind control socket")?;

    let _socket = SocketGuard(args.socket.clone());
    let control_group = args.group.clone();
    let (publisher, _) = Publisher::new(std::time::SystemTime::now());
    let (mut worker, worker_thread) =
        spawn_real(Duration::from_secs(2), publisher).context("start HID worker")?;

    let incoming = async_stream::stream! {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => match AuthenticatedUnixStream::with_control_group(stream, &control_group) {
                    Ok(stream) => yield Ok::<_, std::io::Error>(stream),
                    Err(error) => tracing::warn!(%error, "unable to authenticate Unix peer"),
                },
                Err(error) => {
                    tracing::error!(%error, "unable to accept Unix connection");
                    break;
                }
            }
        }
    };
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let ready_worker = worker.clone();
    let socket_path = args.socket.clone();
    let initial_ready = Arc::new(tokio::sync::Notify::new());
    let readiness = initial_ready.clone();
    let mut ready = tokio::spawn(async move {
        let mut snapshots = ready_worker.snapshots();
        let mut ready = false;
        loop {
            let snapshot = snapshots.borrow_and_update().clone();
            if snapshot.state == ControllerState::Failed {
                anyhow::bail!("cooling controller initialization failed");
            }

            #[cfg(feature = "systemd")]
            let status = match snapshot.state {
                ControllerState::Ready => "cooling controller is ready",
                ControllerState::Degraded => "cooling control is degraded",
                _ => "initializing cooling controller",
            };

            #[cfg(feature = "systemd")]
            notify(&[NotifyState::Status(status)]);

            if snapshot.sequence > 0 && !ready {
                #[cfg(feature = "systemd")]
                notify(&[NotifyState::Ready]);

                tracing::info!(socket = %socket_path.display(), "daemon ready");
                readiness.notify_waiters();
                ready = true;
            }
            snapshots.changed().await?;
        }
        #[allow(unreachable_code)]
        Ok(())
    });

    let shutdown_requested = Arc::new(AtomicBool::new(false));
    let server_shutdown = shutdown_requested.clone();
    let service = ControllerService::new(worker.clone());
    let mut server = tokio::spawn(
        Server::builder()
            .add_service(ControllerServer::new(service))
            .serve_with_incoming_shutdown(incoming, async move {
                tokio::select! {
                    _ = terminate.recv() => {},
                    _ = interrupt.recv() => {},
                }
                server_shutdown.store(true, Ordering::Release);
            }),
    );
    let result = tokio::select! {
        result = &mut server => result
            .context("gRPC server task failed")
            .and_then(|result| result.context("run gRPC server")),
        result = &mut ready => result
            .context("readiness task failed")
            .and_then(|result| result.context("maintain readiness notifications")),
        _ = initial_ready.notified() => {
            if shutdown_requested.load(Ordering::Acquire) {
                Ok(())
            } else {
                tokio::select! {
                    result = server => result
                        .context("gRPC server task failed")
                        .and_then(|result| result.context("run gRPC server")),
                    result = ready => result
                        .context("readiness task failed")
                        .and_then(|result| result.context("maintain readiness notifications")),
                }
            }
        }
    };

    #[cfg(feature = "systemd")]
    notify(&[
        NotifyState::Stopping,
        NotifyState::Status("restoring fixed duty"),
    ]);
    tracing::info!("shutting down cooling controller");
    match timeout(SHUTDOWN_TIMEOUT, worker.shutdown()).await {
        Ok(Ok(_)) => tracing::info!("restored fixed 40 percent duty"),
        Ok(Err(error)) => tracing::error!(?error, "shutdown cooling write failed"),
        Err(_) => tracing::error!("shutdown cooling write timed out"),
    }
    match timeout(
        SHUTDOWN_TIMEOUT,
        tokio::task::spawn_blocking(move || worker_thread.join()),
    )
    .await
    {
        Ok(Ok(Ok(()))) => {}
        Ok(Ok(Err(_))) => tracing::error!("HID worker panicked"),
        Ok(Err(error)) => tracing::error!(%error, "failed to join HID worker task"),
        Err(_) => tracing::error!("HID worker did not stop within the shutdown deadline"),
    }
    result
}

#[cfg(feature = "systemd")]
fn notify(states: &[NotifyState<'_>]) {
    if let Err(error) = sd_notify::notify(states) {
        tracing::warn!(%error, "unable to notify systemd");
    }
}

#[cfg(feature = "systemd")]
fn init_logging() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let journald = tracing_journald::layer()?;

    tracing_subscriber::registry()
        .with(filter)
        .with(journald)
        .try_init()
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}

#[cfg(not(feature = "systemd"))]
fn init_logging() -> anyhow::Result<()> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init()
        .map_err(|error| anyhow::anyhow!(error.to_string()))
}
