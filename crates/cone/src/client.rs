use std::{error::Error, path::Path, time::Duration};

use anyhow::Context;
use tonic::transport::{Channel, Endpoint};
use tonic::{Request, Streaming};

use cone_proto::v1::controller_client::ControllerClient;
use cone_proto::v1::{
    ControllerEvent, GetStatusRequest, GetStatusResponse, SetModeRequest, SetModeResponse,
    StreamEventsRequest,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Client {
    inner: ControllerClient<Channel>,
}

impl Client {
    pub async fn connect(path: &Path) -> anyhow::Result<Self> {
        let channel = connect(path)
            .await
            .map_err(|error| anyhow::anyhow!(error))
            .with_context(|| format!("connect to {}", path.display()))?;

        Ok(Self {
            inner: ControllerClient::new(channel),
        })
    }

    pub async fn get_status(&mut self) -> anyhow::Result<GetStatusResponse> {
        let request = request(GetStatusRequest {});
        Ok(self.inner.get_status(request).await?.into_inner())
    }

    pub async fn set_mode(&mut self, mode: SetModeRequest) -> anyhow::Result<SetModeResponse> {
        let request = request(mode);
        Ok(self.inner.set_mode(request).await?.into_inner())
    }

    pub async fn stream_events(&mut self) -> anyhow::Result<Streaming<ControllerEvent>> {
        let request = request(StreamEventsRequest {});
        Ok(self.inner.stream_events(request).await?.into_inner())
    }
}

async fn connect(path: &Path) -> Result<Channel, Box<dyn Error + Send + Sync>> {
    let path = path.to_str().ok_or("Unix socket path is not valid UTF-8")?;
    let uri = format!("unix://{path}");

    Endpoint::from_shared(uri)?
        .connect_timeout(CONNECT_TIMEOUT)
        .connect()
        .await
        .map_err(Into::into)
}

fn request<T>(message: T) -> Request<T> {
    let mut request = Request::new(message);
    request.set_timeout(REQUEST_TIMEOUT);
    request
}
