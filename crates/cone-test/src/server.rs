use std::{
    io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::SystemTime,
};

use cone_proto::{
    transport::{AuthenticatedUnixStream, PeerIdentity, bind_socket},
    v1::controller_server::ControllerServer,
};
use coned::{
    service::ControllerService,
    worker::{Command, Publisher},
};
use tempfile::TempDir;
use tokio::task::JoinHandle;
use tonic::transport::Server;
use tracing::{debug, warn};

pub struct TestServer {
    directory: Option<TempDir>,
    socket: PathBuf,
    publisher: Publisher,
    commands: Receiver<Command>,
    task: Option<JoinHandle<Result<(), tonic::transport::Error>>>,
}

impl TestServer {
    pub async fn start(peer: PeerIdentity) -> io::Result<Self> {
        Self::start_at(SystemTime::UNIX_EPOCH, peer).await
    }

    pub async fn start_at(started_at: SystemTime, peer: PeerIdentity) -> io::Result<Self> {
        Self::start_at_with_control_group(started_at, Some(peer), "cone").await
    }

    #[doc(hidden)]
    pub async fn start_with_control_group_for_test(control_group: &str) -> io::Result<Self> {
        Self::start_at_with_control_group(SystemTime::UNIX_EPOCH, None, control_group).await
    }

    async fn start_at_with_control_group(
        started_at: SystemTime,
        peer: Option<PeerIdentity>,
        group: &str,
    ) -> io::Result<Self> {
        let directory = tempfile::tempdir()?;
        let socket = directory.path().join("control.sock");
        let listener = bind_socket(&socket)?;
        let group = group.to_owned();
        let (publisher, _) = Publisher::new(started_at);
        let (commands, receiver) = mpsc::channel();
        let handle = publisher.handle(commands);
        let service = ControllerService::new(handle);
        let incoming_socket = socket.clone();
        let incoming = async_stream::stream! {
            let socket = incoming_socket;
            loop {
                let (stream, _) = listener.accept().await?;
                let authenticated = match peer {
                    Some(peer) => Ok(AuthenticatedUnixStream::with_peer_for_test(stream, peer)),
                    None => AuthenticatedUnixStream::with_control_group(stream, &group),
                };
                match authenticated {
                    Ok(stream) => {
                        debug!(socket = %socket.display(), "test server accepted authenticated connection");
                        yield Ok::<_, io::Error>(stream);
                    }
                    Err(error) => warn!(socket = %socket.display(), ?error, "unable to authenticate Unix peer"),
                }
            }
        };
        let server_socket = socket.clone();
        let task = tokio::spawn(async move {
            let result = Server::builder()
                .add_service(ControllerServer::new(service))
                .serve_with_incoming(incoming)
                .await;
            debug!(socket = %server_socket.display(), ?result, "test server task finished");
            result
        });

        Ok(Self {
            directory: Some(directory),
            socket,
            publisher,
            commands: receiver,
            task: Some(task),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket
    }

    pub fn publisher(&self) -> &Publisher {
        &self.publisher
    }

    pub fn publisher_mut(&mut self) -> &mut Publisher {
        &mut self.publisher
    }

    pub fn commands(&self) -> &Receiver<Command> {
        &self.commands
    }

    pub async fn shutdown(mut self) -> io::Result<()> {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
        if let Some(directory) = self.directory.take() {
            directory.close()?;
        }
        Ok(())
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
