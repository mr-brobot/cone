#[cfg(target_os = "linux")]
mod server;

#[cfg(target_os = "linux")]
pub use server::{AuthenticatedUnixStream, AuthorizedPeer, PeerIdentity, authorize, bind_socket};
