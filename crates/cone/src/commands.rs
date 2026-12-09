use std::io::{self, Write};

use tokio_stream::StreamExt;

use cone::client::Client;

use crate::{
    cli::{ApplyArgs, Args, Command, StatusArgs, StreamArgs},
    format,
};

pub async fn execute(args: Args) -> anyhow::Result<()> {
    let mut client = Client::connect(&args.socket).await?;
    let stdout = io::stdout();
    execute_with_client(args.command, &mut client, &mut stdout.lock()).await
}

async fn execute_with_client(
    command: Command,
    client: &mut Client,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    match command {
        Command::Status(args) => get_status(client, &args, output).await?,
        Command::Apply(args) => set_mode(client, &args, output).await?,
        Command::Events(args) => get_events(client, args, output).await?,
    }
    Ok(())
}

async fn get_status(
    client: &mut Client,
    args: &StatusArgs,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let response = client.get_status().await?;
    writeln!(output, "{}", format::status(&response, args.output.format)?)?;
    Ok(())
}

async fn set_mode(
    client: &mut Client,
    args: &ApplyArgs,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let response = client.set_mode(args.into()).await?;
    writeln!(output, "{}", format::mode(&response, args.output.format)?)?;
    Ok(())
}

async fn get_events(
    client: &mut Client,
    args: StreamArgs,
    output: &mut impl Write,
) -> anyhow::Result<()> {
    let mut stream = client.stream_events().await?;

    while let Some(event) = stream.next().await {
        let event = event?;
        let formatted = format::event(&event, args.output.format)?;
        if !formatted.is_empty() {
            writeln!(output, "{formatted}")?;
        }
        output.flush()?;

        if !args.watch {
            break;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        future::Future,
        sync::{Arc, Mutex},
        time::Duration,
    };

    use cone_proto::{transport::PeerIdentity, v1::FanMode};
    use cone_test::TestServer;
    use coned::worker::Command as WorkerCommand;
    use serde_json::Value;

    use super::*;
    use crate::cli::{Mode, OutputArgs, OutputFormat};

    const TIMEOUT: Duration = Duration::from_secs(1);

    #[tokio::test]
    async fn status_command_writes_json_response() {
        let server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
            .await
            .unwrap();
        let mut client = Client::connect(server.socket_path()).await.unwrap();
        let mut output = Vec::new();

        execute_with_client(
            Command::Status(StatusArgs {
                output: OutputArgs {
                    format: OutputFormat::Json,
                },
            }),
            &mut client,
            &mut output,
        )
        .await
        .unwrap();

        let output: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(output["mode"], "FAN_MODE_ADAPTIVE");
        assert_eq!(output["controller"], "CONTROLLER_STATE_STARTING");
        server.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn apply_command_forwards_mode_and_writes_response() {
        let mut server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
            .await
            .unwrap();
        let mut client = Client::connect(server.socket_path()).await.unwrap();
        let mut output = Vec::new();
        let mut request = Box::pin(execute_with_client(
            Command::Apply(ApplyArgs {
                mode: Mode::Fixed,
                output: OutputArgs {
                    format: OutputFormat::Text,
                },
            }),
            &mut client,
            &mut output,
        ));

        let command = receive_worker_command(server.commands(), &mut request).await;
        match command {
            WorkerCommand::SetMode(mode, reply) => {
                assert_eq!(mode, FanMode::Fixed);
                let mut snapshot = server.publisher().current();
                snapshot.mode = FanMode::Fixed;
                snapshot.last_applied = Some(coned::state::AppliedDuty {
                    mode: cone_core::protocol::FanMode::Fixed,
                    duty: 40,
                });
                server.publisher_mut().update(snapshot.clone());
                reply.send(Ok(snapshot)).unwrap();
            }
            WorkerCommand::Shutdown(_) => panic!("unexpected shutdown command"),
        }

        tokio::time::timeout(TIMEOUT, &mut request)
            .await
            .unwrap()
            .unwrap();
        drop(request);
        assert_eq!(
            String::from_utf8(output).unwrap(),
            "mode: Fixed\nhardware: Fixed 40%\n"
        );
        server.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn events_command_writes_only_latest_event_without_watch() {
        let mut server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
            .await
            .unwrap();
        let mut snapshot = server.publisher().current();
        snapshot.sequence = 1;
        snapshot.observed_at = Some(std::time::SystemTime::UNIX_EPOCH);
        server.publisher_mut().publish_observation(snapshot);
        let mut client = Client::connect(server.socket_path()).await.unwrap();
        let mut output = Vec::new();

        tokio::time::timeout(
            TIMEOUT,
            execute_with_client(
                Command::Events(StreamArgs {
                    watch: false,
                    output: OutputArgs {
                        format: OutputFormat::Json,
                    },
                }),
                &mut client,
                &mut output,
            ),
        )
        .await
        .unwrap()
        .unwrap();

        let output: Value = serde_json::from_slice(&output).unwrap();
        assert_eq!(output["sequence"], "1");
        server.shutdown().await.unwrap();
    }

    #[derive(Clone, Default)]
    struct SharedOutput(Arc<Mutex<Vec<u8>>>);

    impl Write for SharedOutput {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn watch_command_writes_subsequent_events() {
        let mut server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
            .await
            .unwrap();
        let mut snapshot = server.publisher().current();
        snapshot.sequence = 1;
        snapshot.observed_at = Some(std::time::SystemTime::UNIX_EPOCH);
        server.publisher_mut().publish_observation(snapshot);
        let mut client = Client::connect(server.socket_path()).await.unwrap();
        let mut output = SharedOutput::default();
        let observed = output.clone();
        let request = execute_with_client(
            Command::Events(StreamArgs {
                watch: true,
                output: OutputArgs {
                    format: OutputFormat::Json,
                },
            }),
            &mut client,
            &mut output,
        );
        tokio::pin!(request);

        tokio::time::timeout(TIMEOUT, async {
            while observed.0.lock().unwrap().is_empty() {
                tokio::select! {
                    result = &mut request => panic!("watch command ended early: {result:?}"),
                    _ = tokio::time::sleep(Duration::from_millis(1)) => {}
                }
            }
        })
        .await
        .unwrap();

        let mut snapshot = server.publisher().current();
        snapshot.sequence = 2;
        server.publisher_mut().publish_observation(snapshot);
        tokio::time::timeout(TIMEOUT, async {
            while observed
                .0
                .lock()
                .unwrap()
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count()
                < 2
            {
                tokio::select! {
                    result = &mut request => panic!("watch command ended early: {result:?}"),
                    _ = tokio::time::sleep(Duration::from_millis(1)) => {}
                }
            }
        })
        .await
        .unwrap();

        drop(request);
        let output = observed.0.lock().unwrap();
        let events: Vec<Value> = String::from_utf8(output.clone())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0]["sequence"], "1");
        assert_eq!(events[1]["sequence"], "2");
        server.shutdown().await.unwrap();
    }

    async fn receive_worker_command<T: std::fmt::Debug>(
        commands: &std::sync::mpsc::Receiver<WorkerCommand>,
        request: &mut (impl Future<Output = T> + Unpin),
    ) -> WorkerCommand {
        tokio::time::timeout(TIMEOUT, async {
            loop {
                if let Ok(command) = commands.try_recv() {
                    return command;
                }
                tokio::select! {
                    response = &mut *request => panic!("request completed before worker command: {response:?}"),
                    _ = tokio::time::sleep(Duration::from_millis(1)) => {}
                }
            }
        })
        .await
        .unwrap()
    }
}
