//! The clients a server knows: those that paired, and those of its own user
//! on its own machine.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::Fingerprint;
use crate::key::private_dir;

/// What a server asks of the record of the clients it knows.
pub trait Peers: Send + Sync {
    fn knows(&self, client: &Fingerprint) -> bool;
    /// Records `client` under `name`, replacing what was recorded for it.
    fn enroll(&self, client: Fingerprint, name: &str) -> io::Result<()>;
}

/// A client a server knows, as it is recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Peer {
    pub name: String,
}

/// The known clients, kept in a JSON file readable by the server's user alone
/// and written whole on every change.
pub struct PeerFile {
    path: PathBuf,
    peers: Mutex<BTreeMap<Fingerprint, Peer>>,
}

impl PeerFile {
    pub fn open(path: impl Into<PathBuf>) -> io::Result<Self> {
        let path = path.into();
        let peers = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            peers: Mutex::new(peers),
        })
    }

    pub fn list(&self) -> BTreeMap<Fingerprint, Peer> {
        self.peers.lock().unwrap().clone()
    }

    /// Forgets `client`; it must pair again to link.
    pub fn forget(&self, client: &Fingerprint) -> io::Result<bool> {
        let mut peers = self.peers.lock().unwrap();
        if !peers.contains_key(client) {
            return Ok(false);
        }
        let mut after = peers.clone();
        after.remove(client);
        write(&self.path, &after)?;
        *peers = after;
        Ok(true)
    }
}

impl Peers for PeerFile {
    fn knows(&self, client: &Fingerprint) -> bool {
        self.peers.lock().unwrap().contains_key(client)
    }

    fn enroll(&self, client: Fingerprint, name: &str) -> io::Result<()> {
        // Known only once on disk, so a key whose record failed to write is
        // not admitted either.
        let mut peers = self.peers.lock().unwrap();
        let mut after = peers.clone();
        after.insert(client, Peer { name: name.into() });
        write(&self.path, &after)?;
        *peers = after;
        Ok(())
    }
}

/// Writes `value` to `path` whole, so a reader sees the old file or the new
/// one, never a part.
pub(crate) fn write(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    private_dir(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, value)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;

    #[test]
    fn an_enrolled_client_is_known_after_the_file_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state/peers.json");
        let client = Identity::generate().fingerprint();
        let peers = PeerFile::open(&path).unwrap();
        assert!(!peers.knows(&client));
        peers.enroll(client, "laptop").unwrap();
        let again = PeerFile::open(&path).unwrap();
        assert!(again.knows(&client));
        assert_eq!(again.list()[&client].name, "laptop");
    }

    #[cfg(unix)]
    #[test]
    fn a_client_whose_record_failed_to_write_is_not_known() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        std::fs::create_dir(&state).unwrap();
        let peers = PeerFile::open(state.join("peers.json")).unwrap();
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o500)).unwrap();
        let client = Identity::generate().fingerprint();
        let enrolled = peers.enroll(client, "laptop");
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(enrolled.is_err());
        assert!(!peers.knows(&client));
    }

    #[test]
    fn a_forgotten_client_is_not_known() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("peers.json");
        let client = Identity::generate().fingerprint();
        let peers = PeerFile::open(&path).unwrap();
        peers.enroll(client, "phone").unwrap();
        assert!(peers.forget(&client).unwrap());
        assert!(!peers.forget(&client).unwrap());
        assert!(!PeerFile::open(&path).unwrap().knows(&client));
    }
}
