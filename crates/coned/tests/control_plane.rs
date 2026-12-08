use std::sync::mpsc;

use cone_proto::{
    transport::{AuthenticatedUnixStream, PeerIdentity, bind_socket},
    v1::{
        FanMode, GetStatusRequest, SetModeRequest, StreamEventsRequest,
        controller_client::ControllerClient, controller_server::ControllerServer,
    },
};
use coned::{
    service::ControllerService,
    worker::{Command, Publisher},
};

use tokio_stream::StreamExt;
use tonic::transport::Server;

use std::{error::Error, path::Path, time::Duration};

use tonic::transport::{Channel, Endpoint};

async fn connect(path: &Path) -> Result<Channel, Box<dyn Error + Send + Sync>> {
    let path = path.to_str().ok_or("Unix socket path is not valid UTF-8")?;
    let endpoint = format!("unix://{path}");
    let timeout = Duration::from_secs(3);

    Endpoint::from_shared(endpoint)?
        .connect_timeout(timeout)
        .connect()
        .await
        .map_err(Into::into)
}

fn test_stream(stream: tokio::net::UnixStream) -> std::io::Result<AuthenticatedUnixStream> {
    let group_name = unsafe {
        let user = libc::getpwuid(libc::geteuid());
        let group = libc::getgrgid((*user).pw_gid);
        std::ffi::CStr::from_ptr((*group).gr_name).to_string_lossy()
    };
    AuthenticatedUnixStream::with_control_group(stream, &group_name)
}

#[tokio::test]
async fn streams_latest_and_subsequent_snapshots_without_device_io() {
    let (mut publisher, _) = Publisher::new(std::time::SystemTime::now());
    let (commands, receiver) = mpsc::channel::<Command>();
    let handle = publisher.handle(commands);
    let path = std::env::temp_dir().join(format!("cone-control-{}.sock", std::process::id()));
    let listener = bind_socket(&path).unwrap();
    let incoming = async_stream::stream! {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let stream = test_stream(stream).unwrap().with_peer_for_test(PeerIdentity { uid: 0, gid: 0 });
            yield Ok::<_, std::io::Error>(stream);
        }
    };
    let service = ControllerService::new(handle.clone());
    let server = tokio::spawn(
        Server::builder()
            .add_service(ControllerServer::new(service))
            .serve_with_incoming(incoming),
    );

    let mut snapshot = publisher.current();
    snapshot.sequence = 1;
    snapshot.observed_at = Some(std::time::SystemTime::now());
    publisher.publish_observation(snapshot);
    let mut client = ControllerClient::new(connect(&path).await.unwrap());
    let mut first = client
        .stream_events(StreamEventsRequest {})
        .await
        .unwrap()
        .into_inner();
    let mut second = client
        .stream_events(StreamEventsRequest {})
        .await
        .unwrap()
        .into_inner();
    assert_eq!(first.next().await.unwrap().unwrap().sequence, 1);
    assert_eq!(second.next().await.unwrap().unwrap().sequence, 1);

    let mut snapshot = publisher.current();
    snapshot.sequence = 2;
    publisher.publish_observation(snapshot);
    assert_eq!(first.next().await.unwrap().unwrap().sequence, 2);
    assert_eq!(second.next().await.unwrap().unwrap().sequence, 2);
    drop(first);
    drop(second);

    let mode = client
        .set_mode(SetModeRequest {
            mode: FanMode::Fixed.into(),
        })
        .await;
    assert!(mode.is_err());
    match receiver.try_recv().unwrap() {
        Command::SetMode(mode, reply) => {
            assert_eq!(mode, FanMode::Fixed);
            let snapshot = publisher.current();
            let _ = reply.send(Ok(snapshot));
        }
        _ => panic!("unexpected command"),
    }

    assert_eq!(
        client
            .get_status(GetStatusRequest {})
            .await
            .unwrap()
            .into_inner()
            .mode(),
        FanMode::Adaptive
    );
    server.abort();
    let _ = server.await;
    std::fs::remove_file(path).unwrap();
}
