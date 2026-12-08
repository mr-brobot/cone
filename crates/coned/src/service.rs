use std::pin::Pin;

use cone_proto::{
    transport::authorize,
    v1::{
        ControllerEvent, FanMode, GetStatusRequest, GetStatusResponse, SetModeRequest,
        SetModeResponse, StreamEventsRequest, controller_server::Controller,
    },
};
use std::time::Duration;
use tokio::{sync::broadcast, time::timeout};
use tokio_stream::Stream;
use tonic::{Request, Response, Status};

use crate::worker::{WorkerError, WorkerHandle};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct ControllerService {
    worker: WorkerHandle,
}

impl ControllerService {
    pub fn new(worker: WorkerHandle) -> Self {
        Self { worker }
    }
}

fn map_worker_error(error: WorkerError) -> Status {
    match error {
        WorkerError::Unavailable => Status::unavailable("HID worker is unavailable"),
        WorkerError::WriteFailed => Status::failed_precondition(
            "the requested hardware write failed; cooling mode was not changed",
        ),
    }
}

#[tonic::async_trait]
impl Controller for ControllerService {
    type StreamEventsStream =
        Pin<Box<dyn Stream<Item = Result<ControllerEvent, Status>> + Send + 'static>>;

    async fn get_status(
        &self,
        request: Request<GetStatusRequest>,
    ) -> Result<Response<GetStatusResponse>, Status> {
        authorize(&request)?;
        timeout(REQUEST_TIMEOUT, async {
            Ok(Response::new(self.worker.snapshot().status()))
        })
        .await
        .map_err(|_| Status::deadline_exceeded("status request timed out"))?
    }

    async fn set_mode(
        &self,
        request: Request<SetModeRequest>,
    ) -> Result<Response<SetModeResponse>, Status> {
        let peer = authorize(&request)?;
        let mode = FanMode::try_from(request.into_inner().mode)
            .map_err(|_| Status::invalid_argument("unknown fan mode"))?;
        if mode == FanMode::Unspecified {
            return Err(Status::invalid_argument("fan mode is required"));
        }
        let snapshot = timeout(REQUEST_TIMEOUT, self.worker.set_mode(mode))
            .await
            .map_err(|_| Status::deadline_exceeded("mode transition timed out"))?
            .map_err(map_worker_error)?;
        tracing::info!(uid = peer.uid, ?mode, "changed daemon mode");
        Ok(Response::new(SetModeResponse {
            mode: snapshot.mode.into(),
            duty: snapshot.last_applied.map(|applied| u32::from(applied.duty)),
        }))
    }

    async fn stream_events(
        &self,
        request: Request<StreamEventsRequest>,
    ) -> Result<Response<Self::StreamEventsStream>, Status> {
        let peer = authorize(&request)?;
        tracing::debug!(uid = peer.uid, "event subscriber connected");
        let latest = self.worker.snapshot().event();
        let mut events = self.worker.subscribe();
        let stream = async_stream::stream! {
            if let Some(latest) = latest {
                yield Ok(latest);
            }
            loop {
                match events.recv().await {
                    Ok(snapshot) => {
                        if let Some(event) = snapshot.event() {
                            yield Ok(event);
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            tracing::debug!(uid = peer.uid, "event subscriber disconnected");
        };
        Ok(Response::new(Box::pin(stream)))
    }
}
