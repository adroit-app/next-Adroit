//! What Adroit carries over Adroit Link besides ACP and MCP: the envelope
//! a session's ACP messages travel in, and the session list, work, file and
//! blob streams. ACP and MCP stay JSON and are never typed here.

pub mod pairing;
pub mod session;
pub mod sessions;
