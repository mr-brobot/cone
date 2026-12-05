mod client;
#[cfg(target_os = "linux")]
mod server;

pub use client::{DEFAULT_REQUEST_TIMEOUT, MODE_REQUEST_TIMEOUT, connect};
#[cfg(target_os = "linux")]
pub use server::{AuthenticatedUnixStream, AuthorizedPeer, PeerIdentity, authorize, bind_socket};
