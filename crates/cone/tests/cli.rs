use std::{sync::mpsc, time::SystemTime};
use tonic::transport::Server;

use cone_proto::{
    transport::{AuthenticatedUnixStream, PeerIdentity, bind_socket},
    v1::controller_server::ControllerServer,
};
use coned::{
    service::ControllerService,
    worker::{Command, Publisher},
};

fn test_group() -> String {
    unsafe {
        let user = libc::getpwuid(libc::geteuid());
        let group = libc::getgrgid((*user).pw_gid);
        std::ffi::CStr::from_ptr((*group).gr_name)
            .to_string_lossy()
            .into_owned()
    }
}

#[tokio::test]
async fn status_json_uses_versioned_protobuf_schema() {
    let (mut publisher, _) = Publisher::new(SystemTime::UNIX_EPOCH);
    let (commands, _receiver) = mpsc::channel::<Command>();
    let handle = publisher.handle(commands);

    let mut snapshot = publisher.current();
    snapshot.sequence = 7;
    snapshot.observed_at = Some(SystemTime::UNIX_EPOCH);
    publisher.update(snapshot);

    let path = std::env::temp_dir().join(format!("cone-cli-{}.sock", std::process::id()));
    let listener = bind_socket(&path).unwrap();
    let incoming = async_stream::stream! {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let stream = AuthenticatedUnixStream::with_control_group(stream, &test_group())
                .unwrap()
                .with_peer_for_test(PeerIdentity { uid: 0, gid: 0 });
            yield Ok::<_, std::io::Error>(stream);
        }
    };
    let service = ControllerService::new(handle);
    let server = tokio::spawn(
        Server::builder()
            .add_service(ControllerServer::new(service))
            .serve_with_incoming(incoming),
    );
    let output = tokio::process::Command::new(env!("CARGO_BIN_EXE_cone"))
        .arg("--socket")
        .arg(&path)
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
    server.abort();
    let _ = server.await;
    std::fs::remove_file(path).unwrap();
}
