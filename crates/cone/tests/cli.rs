use std::time::SystemTime;

use cone_proto::transport::PeerIdentity;
use cone_test::TestServer;

#[tokio::test]
async fn status_json_uses_versioned_protobuf_schema() {
    let mut server = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
        .await
        .unwrap();
    let mut snapshot = server.publisher().current();
    snapshot.sequence = 7;
    snapshot.observed_at = Some(SystemTime::UNIX_EPOCH);
    server.publisher_mut().update(snapshot);

    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_cone"))
        .arg("--socket")
        .arg(server.socket_path())
        .args(["status", "--format", "json"])
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["mode"], "FAN_MODE_ADAPTIVE");
    assert_eq!(json["controller"], "CONTROLLER_STATE_STARTING");
    assert_eq!(json["started"], "1970-01-01T00:00:00+00:00");
    server.shutdown().await.unwrap();
}
