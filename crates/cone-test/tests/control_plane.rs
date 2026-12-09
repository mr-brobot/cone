#![cfg(target_os = "linux")]

use std::{
    future::Future,
    sync::mpsc::Receiver,
    time::{Duration, SystemTime},
};

use cone::client::Client;
use cone_proto::{
    transport::PeerIdentity,
    v1::{FanMode, SetModeRequest},
};
use cone_test::TestServer;
use coned::worker::Command;
use tokio_stream::StreamExt;
use tonic::Code;

const TIMEOUT: Duration = Duration::from_secs(1);

async fn receive_command<T: std::fmt::Debug>(
    commands: &Receiver<Command>,
    request: &mut (impl Future<Output = T> + Unpin),
) -> Command {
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

#[tokio::test]
async fn streams_latest_and_subsequent_snapshots_to_each_subscriber() {
    let mut server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
        .await
        .unwrap();
    let mut snapshot = server.publisher().current();
    snapshot.sequence = 1;
    snapshot.observed_at = Some(SystemTime::UNIX_EPOCH);
    server.publisher_mut().publish_observation(snapshot);

    let mut client = Client::connect(server.socket_path()).await.unwrap();
    let mut first = client.stream_events().await.unwrap();
    let mut second = client.stream_events().await.unwrap();
    assert_eq!(
        tokio::time::timeout(TIMEOUT, first.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .sequence,
        1
    );
    assert_eq!(
        tokio::time::timeout(TIMEOUT, second.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .sequence,
        1
    );

    let mut snapshot = server.publisher().current();
    snapshot.sequence = 2;
    server.publisher_mut().publish_observation(snapshot);
    assert_eq!(
        tokio::time::timeout(TIMEOUT, first.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .sequence,
        2
    );
    assert_eq!(
        tokio::time::timeout(TIMEOUT, second.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap()
            .sequence,
        2
    );

    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn forwards_mode_change_and_returns_worker_snapshot() {
    let mut server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
        .await
        .unwrap();
    let mut client = Client::connect(server.socket_path()).await.unwrap();
    let request = client.set_mode(SetModeRequest {
        mode: FanMode::Fixed.into(),
    });
    tokio::pin!(request);

    let command = receive_command(server.commands(), &mut request).await;
    match command {
        Command::SetMode(mode, reply) => {
            assert_eq!(mode, FanMode::Fixed);
            let mut snapshot = server.publisher().current();
            snapshot.mode = FanMode::Fixed;
            server.publisher_mut().update(snapshot.clone());
            reply.send(Ok(snapshot)).unwrap();
        }
        Command::Shutdown(_) => panic!("unexpected shutdown command"),
    }

    let response = tokio::time::timeout(TIMEOUT, &mut request)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(response.mode(), FanMode::Fixed);
    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn reports_unavailable_when_worker_drops_command() {
    let server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
        .await
        .unwrap();
    let mut client = Client::connect(server.socket_path()).await.unwrap();
    let request = client.set_mode(SetModeRequest {
        mode: FanMode::Fixed.into(),
    });
    tokio::pin!(request);

    let command = receive_command(server.commands(), &mut request).await;
    drop(command);

    let error = tokio::time::timeout(TIMEOUT, &mut request)
        .await
        .unwrap()
        .unwrap_err();
    let status = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<tonic::Status>())
        .unwrap();
    assert_eq!(status.code(), Code::Unavailable);
    server.shutdown().await.unwrap();
}
