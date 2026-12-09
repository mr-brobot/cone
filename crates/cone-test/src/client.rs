use std::{error::Error, path::Path, time::Duration};

use tonic::transport::{Channel, Endpoint};

pub async fn connect(path: &Path) -> Result<Channel, Box<dyn Error + Send + Sync>> {
    let path = path.to_str().ok_or("Unix socket path is not valid UTF-8")?;
    Endpoint::from_shared(format!("unix://{path}"))?
        .connect_timeout(Duration::from_secs(3))
        .connect()
        .await
        .map_err(Into::into)
}
