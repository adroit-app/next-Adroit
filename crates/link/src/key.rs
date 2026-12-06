//! The static key each side of a link holds, and the fingerprint the other
//! side knows it by.

use std::fmt;
#[cfg(feature = "native")]
use std::io::{Read, Write};
#[cfg(feature = "native")]
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::Error;

/// What a peer's public key is known by: the SHA-256 of its 32 bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fingerprint([u8; 32]);

impl Fingerprint {
    pub fn of(public: impl AsRef<[u8]>) -> Self {
        Self(Sha256::digest(public.as_ref()).into())
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex::encode(self.0))
    }
}

impl fmt::Debug for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Fingerprint({self})")
    }
}

impl std::str::FromStr for Fingerprint {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self, Error> {
        let mut bytes = [0; 32];
        hex::decode_to_slice(text.trim(), &mut bytes).map_err(|_| Error::Fingerprint)?;
        Ok(Self(bytes))
    }
}

impl serde::Serialize for Fingerprint {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for Fingerprint {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A side's own X25519 key pair.
#[derive(Clone)]
pub struct Identity {
    private: [u8; 32],
    public: [u8; 32],
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("fingerprint", &self.fingerprint())
            .finish_non_exhaustive()
    }
}

impl Identity {
    pub fn generate() -> Self {
        let mut private = [0; 32];
        getrandom::fill(&mut private).expect("the system's random source");
        Self {
            public: public_of(&private),
            private,
        }
    }

    #[cfg(feature = "native")]
    /// The key kept at `path`, made and written there, readable by this user
    /// alone, when there is none yet.
    pub fn load_or_create(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        if let Some(private) = read_private(path)? {
            return Self::from_private(private);
        }
        let identity = Self::generate();
        write_private(path, &identity.private)?;
        // Another process may have written its own key first; the one on
        // disk is the one both go on with.
        match read_private(path)? {
            Some(private) => Self::from_private(private),
            None => Err(Error::Key),
        }
    }

    #[cfg(feature = "native")]
    fn from_private(private: Vec<u8>) -> Result<Self, Error> {
        let private: [u8; 32] = private.try_into().map_err(|_| Error::Key)?;
        let public = public_of(&private);
        Ok(Self { private, public })
    }

    /// The key made from its secret, as a platform's own key store kept it.
    pub fn from_secret(secret: [u8; 32]) -> Self {
        Self {
            public: public_of(&secret),
            private: secret,
        }
    }

    /// The secret, for a platform's own key store to keep, such as the
    /// Keychain; anyone holding it is this side of every link.
    pub fn secret(&self) -> [u8; 32] {
        self.private
    }

    pub fn public(&self) -> &[u8; 32] {
        &self.public
    }

    pub(crate) fn private(&self) -> &[u8; 32] {
        &self.private
    }

    pub fn fingerprint(&self) -> Fingerprint {
        Fingerprint::of(self.public)
    }
}

fn public_of(private: &[u8; 32]) -> [u8; 32] {
    x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(*private)).to_bytes()
}

#[cfg(feature = "native")]
fn read_private(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        // SAFETY: getuid has no preconditions.
        if metadata.uid() != unsafe { libc::getuid() } || metadata.mode() & 0o077 != 0 {
            return Err(Error::Exposed(path.to_path_buf()));
        }
    }
    let mut bytes = Vec::new();
    (&mut file).take(64).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

#[cfg(feature = "native")]
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        private_dir(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(())
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(feature = "native")]
/// Makes `dir` and its missing parents, the ones made readable by this user
/// alone.
pub(crate) fn private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_reads_back_from_how_it_is_written() {
        let fingerprint = Identity::generate().fingerprint();
        assert_eq!(fingerprint.to_string().len(), 64);
        assert_eq!(
            fingerprint.to_string().parse::<Fingerprint>().unwrap(),
            fingerprint
        );
        assert!("not hex".parse::<Fingerprint>().is_err());
    }

    #[test]
    fn a_key_kept_on_disk_is_the_same_key_when_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keys/link.key");
        let first = Identity::load_or_create(&path).unwrap();
        let again = Identity::load_or_create(&path).unwrap();
        assert_eq!(first.fingerprint(), again.fingerprint());
        assert_eq!(first.public(), again.public());
    }

    #[cfg(unix)]
    #[test]
    fn a_key_others_can_read_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("link.key");
        Identity::load_or_create(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            Identity::load_or_create(&path),
            Err(Error::Exposed(_))
        ));
    }

    #[test]
    fn the_public_key_is_derived_from_the_private_key() {
        let identity = Identity::generate();
        assert_eq!(&public_of(identity.private()), identity.public());
    }
}
