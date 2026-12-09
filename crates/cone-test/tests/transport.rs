#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;

use cone_proto::{
    transport::PeerIdentity,
    v1::{FanMode, GetStatusRequest, SetModeRequest, controller_client::ControllerClient},
};
use cone_test::TestServer;
use tonic::Code;

#[tokio::test]
async fn serves_real_service_to_authorized_peer() {
    let server = TestServer::start(PeerIdentity { uid: 0, gid: 1000 })
        .await
        .unwrap();
    assert_eq!(
        std::fs::metadata(server.socket_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o660
    );

    let mut client = ControllerClient::new(cone_test::connect(server.socket_path()).await.unwrap());
    let status = client
        .get_status(GetStatusRequest {})
        .await
        .unwrap()
        .into_inner();
    assert_eq!(status.mode(), FanMode::Adaptive);

    let error = client
        .set_mode(SetModeRequest { mode: 0 })
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::InvalidArgument);

    server.shutdown().await.unwrap();
}

#[tokio::test]
async fn denies_unauthorized_peer_on_real_rpc() {
    let server = TestServer::start(PeerIdentity {
        uid: 1000,
        gid: 1000,
    })
    .await
    .unwrap();
    let mut client = ControllerClient::new(cone_test::connect(server.socket_path()).await.unwrap());

    let error = client.get_status(GetStatusRequest {}).await.unwrap_err();
    assert_eq!(error.code(), Code::PermissionDenied);

    server.shutdown().await.unwrap();
}
