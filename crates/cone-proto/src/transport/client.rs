use std::{error::Error, path::Path, time::Duration};

use tonic::transport::{Channel, Endpoint};

pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
pub const MODE_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub async fn connect(path: &Path) -> Result<Channel, Box<dyn Error + Send + Sync>> {
    let path = path.to_str().ok_or("Unix socket path is not valid UTF-8")?;
    let endpoint = format!("unix://{path}");
    Endpoint::from_shared(endpoint)?
        .connect_timeout(DEFAULT_REQUEST_TIMEOUT)
        .connect()
        .await
        .map_err(Into::into)
}
