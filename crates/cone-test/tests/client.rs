#![cfg(target_os = "linux")]

use std::time::{Duration, SystemTime};

use cone::client::Client;
use cone_proto::{
    transport::PeerIdentity,
    v1::{ControllerState, DeviceState, FanMode},
};
use cone_test::TestServer;
use coned::state::AppliedDuty;
use tonic::Code;

const TIMEOUT: Duration = Duration::from_secs(1);

fn status_code(error: &anyhow::Error) -> Code {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<tonic::Status>())
        .map(tonic::Status::code)
        .unwrap()
}

#[tokio::test]
async fn connects_and_returns_current_status() {
    let mut server = TestServer::start_at(
        SystemTime::UNIX_EPOCH + Duration::from_secs(10),
        PeerIdentity { uid: 0, gid: 0 },
    )
    .await
    .unwrap();
    let mut snapshot = server.publisher().current();
    snapshot.state = ControllerState::Ready;
    snapshot.device_state = DeviceState::Connected;
    snapshot.last_applied = Some(AppliedDuty {
        mode: cone_core::protocol::FanMode::Fixed,
        duty: 40,
    });
    server.publisher_mut().update(snapshot);

    let mut client = Client::connect(server.socket_path()).await.unwrap();
    let status = tokio::time::timeout(TIMEOUT, client.get_status())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status.controller(), ControllerState::Ready);
    assert_eq!(status.device(), DeviceState::Connected);
    assert_eq!(status.mode(), FanMode::Adaptive);
    assert_eq!(status.duty, Some(40));
    assert_eq!(status.started.unwrap().seconds, 10);

    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn reports_connection_path_when_socket_is_missing() {
    let directory = tempfile::tempdir().unwrap();
    let socket = directory.path().join("missing.sock");

    let error = tokio::time::timeout(TIMEOUT, Client::connect(&socket))
        .await
        .unwrap()
        .err()
        .unwrap();
    assert!(error.to_string().contains(&socket.display().to_string()));
}

#[tokio::test]
async fn reports_authorization_error_from_service() {
    let server = TestServer::start(PeerIdentity {
        uid: 1000,
        gid: 1000,
    })
    .await
    .unwrap();
    let mut client = Client::connect(server.socket_path()).await.unwrap();

    let error = tokio::time::timeout(TIMEOUT, client.get_status())
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(status_code(&error), Code::PermissionDenied);

    server.shutdown().await.unwrap();
}
