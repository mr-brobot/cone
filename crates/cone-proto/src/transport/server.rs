use std::{
    fs, io,
    os::unix::fs::{FileTypeExt, PermissionsExt},
    path::Path,
    pin::Pin,
    task::{Context, Poll},
};

use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::UnixStream,
};
use tonic::{Request, Status, transport::server::Connected};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerIdentity {
    pub uid: u32,
    pub gid: u32,
}

impl PeerIdentity {
    pub fn is_authorized(self, control_group: u32, supplementary_groups: &[u32]) -> bool {
        self.uid == 0 || self.gid == control_group || supplementary_groups.contains(&control_group)
    }
}

#[derive(Clone, Debug)]
pub struct AuthorizedPeer {
    peer: PeerIdentity,
    control_group: u32,
    supplementary_groups: Vec<u32>,
}

#[derive(Debug)]
pub struct AuthenticatedUnixStream {
    inner: UnixStream,
    peer: PeerIdentity,
    control_group: u32,
    supplementary_groups: Vec<u32>,
}

impl AuthenticatedUnixStream {
    pub fn new(inner: UnixStream) -> io::Result<Self> {
        Self::with_control_group(inner, "cone")
    }

    pub fn with_control_group(inner: UnixStream, control_group: &str) -> io::Result<Self> {
        let credentials = inner.peer_cred()?;
        let uid = credentials.uid();
        let name = unsafe {
            let user = libc::getpwuid(uid);
            if user.is_null() || (*user).pw_name.is_null() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "unable to resolve Unix peer user",
                ));
            }
            std::ffi::CStr::from_ptr((*user).pw_name).to_owned()
        };
        let control_group = unsafe {
            let group_name = std::ffi::CString::new(control_group)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid group name"))?;
            let group = libc::getgrnam(group_name.as_ptr());
            if group.is_null() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "the cone authorization group does not exist",
                ));
            }
            (*group).gr_gid
        };
        let mut groups = vec![0; 32];
        let mut count = groups.len() as i32;
        let result = unsafe {
            libc::getgrouplist(
                name.as_ptr(),
                credentials.gid(),
                groups.as_mut_ptr(),
                &mut count,
            )
        };
        if result < 0 {
            groups.resize(count.max(0) as usize, 0);
            let result = unsafe {
                libc::getgrouplist(
                    name.as_ptr(),
                    credentials.gid(),
                    groups.as_mut_ptr(),
                    &mut count,
                )
            };
            if result < 0 {
                return Err(io::Error::other("unable to read Unix peer groups"));
            }
        }
        groups.truncate(count.max(0) as usize);
        Ok(Self {
            inner,
            peer: PeerIdentity {
                uid,
                gid: credentials.gid(),
            },
            control_group,
            supplementary_groups: groups,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn with_peer_for_test(inner: UnixStream, peer: PeerIdentity) -> Self {
        Self {
            inner,
            peer,
            control_group: 0,
            supplementary_groups: Vec::new(),
        }
    }
}

impl Connected for AuthenticatedUnixStream {
    type ConnectInfo = AuthorizedPeer;

    fn connect_info(&self) -> Self::ConnectInfo {
        AuthorizedPeer {
            peer: self.peer,
            control_group: self.control_group,
            supplementary_groups: self.supplementary_groups.clone(),
        }
    }
}

impl AsyncRead for AuthenticatedUnixStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for AuthenticatedUnixStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

pub fn authorize<T>(request: &Request<T>) -> Result<PeerIdentity, Status> {
    let identity = request
        .extensions()
        .get::<AuthorizedPeer>()
        .ok_or_else(|| Status::unauthenticated("Unix peer credentials are unavailable"))?;
    if identity
        .peer
        .is_authorized(identity.control_group, &identity.supplementary_groups)
    {
        Ok(identity.peer)
    } else {
        Err(Status::permission_denied(
            "root or membership in the cone group is required",
        ))
    }
}

pub fn bind_socket(path: &Path) -> io::Result<tokio::net::UnixListener> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_socket() => fs::remove_file(path)?,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "refusing to replace a non-socket path",
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = tokio::net::UnixListener::bind(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_credentials() {
        let error = authorize(&Request::new(())).unwrap_err();
        assert_eq!(error.code(), tonic::Code::Unauthenticated);
    }

    #[test]
    fn permits_root_or_cone_group() {
        assert!(PeerIdentity { uid: 0, gid: 1000 }.is_authorized(42, &[]));
        assert!(PeerIdentity { uid: 1000, gid: 42 }.is_authorized(42, &[]));
        assert!(
            PeerIdentity {
                uid: 1000,
                gid: 1000
            }
            .is_authorized(42, &[42])
        );
        assert!(
            !PeerIdentity {
                uid: 1000,
                gid: 1000
            }
            .is_authorized(42, &[])
        );
    }

    #[tokio::test]
    async fn reads_linux_peer_credentials() {
        let (client, server) = UnixStream::pair().unwrap();
        let group_name = unsafe {
            let user = libc::getpwuid(libc::geteuid());
            assert!(!user.is_null());
            let group = libc::getgrgid((*user).pw_gid);
            assert!(!group.is_null());
            std::ffi::CStr::from_ptr((*group).gr_name)
                .to_string_lossy()
                .into_owned()
        };
        let stream = AuthenticatedUnixStream::with_control_group(server, &group_name).unwrap();
        assert_eq!(stream.peer.uid, unsafe { libc::geteuid() });
        assert_eq!(stream.peer.gid, unsafe { libc::getegid() });
        drop(client);
    }
}
