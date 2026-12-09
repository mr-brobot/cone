#![cfg(target_os = "linux")]

use std::sync::{Arc, Mutex};

use cone_proto::transport::PeerIdentity;
use cone_test::TestServer;

#[derive(Clone, Default)]
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuffer {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl LogBuffer {
    fn contents(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[tokio::test]
async fn shutdown_removes_unique_socket_directory() {
    let first = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
        .await
        .unwrap();
    let second = TestServer::start(PeerIdentity { uid: 0, gid: 0 })
        .await
        .unwrap();
    let first_socket = first.socket_path().to_path_buf();
    let second_socket = second.socket_path().to_path_buf();
    assert_ne!(first_socket, second_socket);

    first.shutdown().await.unwrap();
    assert!(!first_socket.exists());
    assert!(second_socket.exists());

    second.shutdown().await.unwrap();
    assert!(!second_socket.exists());
}

#[tokio::test]
async fn logs_authentication_failures_without_stopping_the_server() {
    let logs = LogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .without_time()
        .with_writer({
            let logs = logs.clone();
            move || logs.clone()
        })
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let server =
        TestServer::start_with_control_group_for_test("cone-test-group-that-does-not-exist")
            .await
            .unwrap();
    let mut client = cone::client::Client::connect(server.socket_path())
        .await
        .unwrap();
    let error = client.get_status().await.unwrap_err();
    assert!(error.to_string().contains("transport error"));
    server.shutdown().await.unwrap();

    let logs = logs.contents();
    let steps = [
        "unable to authenticate Unix peer",
        "the cone authorization group does not exist",
    ];
    let mut previous = 0;
    for step in steps {
        let position = logs[previous..]
            .find(step)
            .unwrap_or_else(|| panic!("missing diagnostic {step:?} in logs:\n{logs}"))
            + previous;
        previous = position + step.len();
    }
}
