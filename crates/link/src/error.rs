use std::path::PathBuf;

use crate::Fingerprint;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("the key file does not hold a key")]
    Key,
    #[error("{0} may be read by others; a key must be readable by its owner alone")]
    Exposed(PathBuf),
    #[error("a fingerprint is 64 hexadecimal digits")]
    Fingerprint,
    #[error("the link broke its protocol: {0}")]
    Protocol(&'static str),
    #[error("expected the server {expected}, but {found} answered")]
    Stranger {
        expected: Fingerprint,
        found: Fingerprint,
    },
    #[error("the server refused the link: {0}")]
    Refused(String),
    #[error("the link is closed")]
    Closed,
    #[error("the message is too long")]
    TooLarge,
    #[error("the stream was reset: {0}")]
    Reset(String),
    #[error("the link took too long")]
    Timeout,
}
