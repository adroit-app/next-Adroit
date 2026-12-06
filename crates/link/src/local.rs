//! A server and its clients on the same machine: the server leaves its key's
//! fingerprint in a folder only its user can read, and a client of that user
//! reads it there, so the two link with no pairing and through the same
//! handshake as a remote link.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Error, Fingerprint, Identity};

/// The file in a server's state folder that names its key.
pub const SERVER_FILE: &str = "server.json";

/// The socket in a server's state folder that its clients on this machine
/// link through.
pub const SOCKET_FILE: &str = "link.sock";

#[derive(Serialize, Deserialize)]
struct ServerFile {
    fingerprint: Fingerprint,
}

/// Leaves `identity`'s fingerprint in `dir` for this user's clients.
pub fn publish(dir: impl AsRef<Path>, identity: &Identity) -> io::Result<()> {
    crate::peers::write(
        &dir.as_ref().join(SERVER_FILE),
        &ServerFile {
            fingerprint: identity.fingerprint(),
        },
    )
}

/// The key of the server whose state folder is `dir`.
pub fn server_in(dir: impl AsRef<Path>) -> Result<Fingerprint, Error> {
    let path = dir.as_ref().join(SERVER_FILE);
    let bytes = std::fs::read(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(&path)?;
        // SAFETY: getuid has no preconditions.
        if metadata.uid() != unsafe { libc::getuid() } {
            return Err(Error::Exposed(path));
        }
    }
    let file: ServerFile = serde_json::from_slice(&bytes)
        .map_err(|_| Error::Protocol("the server's file does not read"))?;
    Ok(file.fingerprint)
}

/// Where a link on a Unix socket came from: a process of this user, or
/// another's.
#[cfg(unix)]
pub fn origin_of(stream: &tokio::net::UnixStream) -> io::Result<crate::Origin> {
    // SAFETY: getuid has no preconditions.
    let me = unsafe { libc::getuid() };
    Ok(if stream.peer_cred()?.uid() == me {
        crate::Origin::SameUser
    } else {
        crate::Origin::Elsewhere
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_reads_the_key_the_server_left() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let server = Identity::generate();
        publish(&state, &server).unwrap();
        assert_eq!(server_in(&state).unwrap(), server.fingerprint());
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_and_file_are_readable_by_this_user_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        publish(&state, &Identity::generate()).unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&state), 0o700);
        assert_eq!(mode(&state.join(SERVER_FILE)), 0o600);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_process_of_this_user_on_the_socket_is_of_the_same_user() {
        let (a, _b) = tokio::net::UnixStream::pair().unwrap();
        assert_eq!(origin_of(&a).unwrap(), crate::Origin::SameUser);
    }
}
