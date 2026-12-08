#![cfg(target_os = "linux")]

use std::{
    os::unix::fs::PermissionsExt,
    pin::Pin,
    task::{Context, Poll},
    time::SystemTime,
};

use cone_proto::{
    timestamp,
    transport::{AuthenticatedUnixStream, AuthorizedPeer, PeerIdentity, authorize, bind_socket},
    v1::{
        ControllerEvent, ControllerState, DeviceState, FanMode, GetStatusRequest,
        GetStatusResponse, SetModeRequest, SetModeResponse, StreamEventsRequest,
        controller_client::ControllerClient,
        controller_server::{Controller, ControllerServer},
    },
};

use tokio_stream::Stream;
use tonic::{Request, Response, Status, transport::Server};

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

#[derive(Debug)]
enum Incoming {
    Authorized(AuthenticatedUnixStream),
}

impl tonic::transport::server::Connected for Incoming {
    type ConnectInfo = AuthorizedPeer;

    fn connect_info(&self) -> Self::ConnectInfo {
        match self {
            Self::Authorized(stream) => stream.connect_info(),
        }
    }
}

impl tokio::io::AsyncRead for Incoming {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Authorized(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl tokio::io::AsyncWrite for Incoming {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Authorized(stream) => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Authorized(stream) => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Authorized(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

#[derive(Default)]
struct TransportService;

#[tonic::async_trait]
impl Controller for TransportService {
    type StreamEventsStream =
        Pin<Box<dyn Stream<Item = Result<ControllerEvent, Status>> + Send + 'static>>;

    async fn get_status(
        &self,
        request: Request<GetStatusRequest>,
    ) -> Result<Response<GetStatusResponse>, Status> {
        authorize(&request)?;
        Ok(Response::new(GetStatusResponse {
            controller: ControllerState::Ready.into(),
            mode: FanMode::Adaptive.into(),
            device: DeviceState::Connected.into(),
            started: Some(timestamp(SystemTime::UNIX_EPOCH)),
            cpu: None,
            gpu: None,
            chassis: None,
            duty: Some(40),
            error: None,
        }))
    }

    async fn set_mode(
        &self,
        request: Request<SetModeRequest>,
    ) -> Result<Response<SetModeResponse>, Status> {
        authorize(&request)?;
        let mode = FanMode::try_from(request.into_inner().mode)
            .map_err(|_| Status::invalid_argument("unknown fan mode"))?;
        if mode == FanMode::Unspecified {
            return Err(Status::invalid_argument("fan mode is required"));
        }
        Ok(Response::new(SetModeResponse {
            mode: mode.into(),
            duty: None,
        }))
    }

    async fn stream_events(
        &self,
        request: Request<StreamEventsRequest>,
    ) -> Result<Response<Self::StreamEventsStream>, Status> {
        authorize(&request)?;
        Err(Status::unimplemented("events arrive with the worker"))
    }
}

#[tokio::test]
async fn serves_versioned_api_over_authenticated_unix_socket() {
    let path = std::env::temp_dir().join(format!("cone-transport-{}.sock", std::process::id()));
    let listener = bind_socket(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o660
    );

    let incoming = async_stream::stream! {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            yield Ok::<_, std::io::Error>(Incoming::Authorized(
                test_stream(stream)
                    .unwrap()
                    .with_peer_for_test(PeerIdentity { uid: 0, gid: 1000 }),
            ));
        }
    };
    let server = tokio::spawn(
        Server::builder()
            .add_service(ControllerServer::new(TransportService))
            .serve_with_incoming(incoming),
    );

    let channel = connect(&path).await.unwrap();
    let mut client = ControllerClient::new(channel);
    let status = client
        .get_status(GetStatusRequest {})
        .await
        .unwrap()
        .into_inner();
    assert_eq!(status.mode(), FanMode::Adaptive);
    assert_eq!(status.duty, Some(40));

    assert_eq!(
        client
            .set_mode(SetModeRequest { mode: 0 })
            .await
            .unwrap_err()
            .code(),
        tonic::Code::InvalidArgument
    );

    server.abort();
    let _ = server.await;
    std::fs::remove_file(path).unwrap();
}

#[test]
fn rejects_missing_credentials() {
    let error = authorize(&Request::new(GetStatusRequest {})).unwrap_err();
    assert_eq!(error.code(), tonic::Code::Unauthenticated);
}

#[tokio::test]
async fn denies_unauthorized_peer_on_real_rpc() {
    let path = std::env::temp_dir().join(format!("cone-denied-{}.sock", std::process::id()));
    let listener = bind_socket(&path).unwrap();
    let incoming = async_stream::stream! {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let stream = test_stream(stream)
                .unwrap()
                .with_peer_for_test(PeerIdentity { uid: 1000, gid: 1000 });
            yield Ok::<_, std::io::Error>(Incoming::Authorized(stream));
        }
    };
    let server = tokio::spawn(
        Server::builder()
            .add_service(ControllerServer::new(TransportService))
            .serve_with_incoming(incoming),
    );
    let mut client = ControllerClient::new(connect(&path).await.unwrap());
    let error = client.get_status(GetStatusRequest {}).await.unwrap_err();
    assert_eq!(error.code(), tonic::Code::PermissionDenied);
    server.abort();
    let _ = server.await;
    std::fs::remove_file(path).unwrap();
}
