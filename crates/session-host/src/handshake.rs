//! What the session host says to the agent before any client is let in: it
//! initializes the agent and opens the one session it hosts. Clients then
//! share that session rather than each opening their own.

use std::io;
use std::path::Path;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncWrite, AsyncWriteExt};

use crate::line::{Line, Lines};

/// Ids of the host's own requests. Strings, so they never meet the numbers
/// the router gives clients' requests.
const INITIALIZE: &str = "adroit-host-initialize";
const NEW_SESSION: &str = "adroit-host-session-new";

/// The session the host opened.
#[derive(Debug, PartialEq)]
pub struct Opened {
    /// What the agent answered `initialize` with.
    pub initialized: Value,
    /// The agent's id for the session.
    pub session: String,
    /// What else the agent sent meanwhile, in order: it is the session's too.
    pub early: Vec<Value>,
}

/// Initializes the agent over ACP v2 and opens a session working in `cwd`.
pub async fn open(
    to: &mut (impl AsyncWrite + Unpin),
    from: &mut Lines<impl AsyncBufRead + Unpin>,
    cwd: &Path,
) -> io::Result<Opened> {
    let mut early = Vec::new();
    let initialized = ask(
        to,
        from,
        &mut early,
        INITIALIZE,
        "initialize",
        json!({
            "protocolVersion": 2,
            "info": {"name": "adroit", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {},
        }),
    )
    .await?;
    let opened = ask(
        to,
        from,
        &mut early,
        NEW_SESSION,
        "session/new",
        json!({"cwd": cwd}),
    )
    .await?;
    let session = opened["sessionId"]
        .as_str()
        .ok_or_else(|| io::Error::other(format!("session/new answered no sessionId: {opened}")))?
        .to_string();
    Ok(Opened {
        initialized,
        session,
        early,
    })
}

/// Sends a request and waits for its result, keeping whatever else arrives.
async fn ask(
    to: &mut (impl AsyncWrite + Unpin),
    from: &mut Lines<impl AsyncBufRead + Unpin>,
    early: &mut Vec<Value>,
    id: &str,
    method: &str,
    params: Value,
) -> io::Result<Value> {
    let mut line = serde_json::to_vec(&json!({
        "jsonrpc": "2.0", "id": id, "method": method, "params": params,
    }))?;
    line.push(b'\n');
    to.write_all(&line).await?;
    to.flush().await?;
    while let Some(line) = from.next().await? {
        let Line::Whole(line) = line else {
            return Err(too_large());
        };
        // As anywhere else, a line that is not JSON is not ACP.
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if message.get("method").is_none() && message["id"] == id {
            if let Some(error) = message.get("error") {
                return Err(io::Error::other(format!(
                    "the agent refused {method}: {error}"
                )));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
        early.push(message);
    }
    Err(io::Error::other(format!(
        "the agent ended before it answered {method}"
    )))
}

/// Why the session ends when the agent sends a message longer than the most
/// one may be: what it held cannot be read, so whatever waits on it would
/// wait for good.
pub fn too_large() -> io::Error {
    io::Error::other("the agent sent a message larger than a session's message may be")
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncBufReadExt, BufReader, duplex};

    use super::*;

    /// Runs `open` against an agent that reads each request and answers with
    /// the lines `answer` gives for it.
    async fn open_with(
        answer: impl Fn(&Value) -> Vec<Value> + Send + 'static,
    ) -> io::Result<Opened> {
        let (host, agent) = duplex(1 << 16);
        let (host_read, mut host_write) = tokio::io::split(host);
        let (agent_read, mut agent_write) = tokio::io::split(agent);
        tokio::spawn(async move {
            let mut requests = BufReader::new(agent_read).lines();
            while let Ok(Some(line)) = requests.next_line().await {
                let request: Value = serde_json::from_str(&line).unwrap();
                for reply in answer(&request) {
                    let mut out = serde_json::to_vec(&reply).unwrap();
                    out.push(b'\n');
                    agent_write.write_all(&out).await.unwrap();
                }
            }
        });
        let mut lines = Lines::new(BufReader::new(host_read), 4096);
        open(&mut host_write, &mut lines, Path::new("/work")).await
    }

    fn result(request: &Value, result: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": request["id"], "result": result})
    }

    #[tokio::test]
    async fn the_agent_is_initialized_over_v2_then_asked_for_a_session_in_the_folder() {
        let opened = open_with(|request| match request["method"].as_str() {
            Some("initialize") => {
                assert_eq!(request["params"]["protocolVersion"], 2);
                vec![result(request, json!({"protocolVersion": 2}))]
            }
            Some("session/new") => {
                assert_eq!(request["params"]["cwd"], "/work");
                vec![result(request, json!({"sessionId": "s1"}))]
            }
            _ => vec![],
        })
        .await
        .unwrap();

        assert_eq!(
            opened,
            Opened {
                initialized: json!({"protocolVersion": 2}),
                session: "s1".into(),
                early: vec![],
            }
        );
    }

    #[tokio::test]
    async fn what_the_agent_sends_before_it_answers_is_kept_in_order() {
        let update =
            |n: u32| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"n": n}});
        let opened = open_with(move |request| match request["method"].as_str() {
            Some("initialize") => vec![update(1), result(request, json!({}))],
            Some("session/new") => vec![update(2), result(request, json!({"sessionId": "s1"}))],
            _ => vec![],
        })
        .await
        .unwrap();

        assert_eq!(opened.early, vec![update(1), update(2)]);
    }

    #[tokio::test]
    async fn a_message_longer_than_the_most_while_opening_is_an_error() {
        let error = open_with(|request| {
            vec![
                json!({"jsonrpc": "2.0", "method": "session/update", "params": {"pad": "x".repeat(8192)}}),
                result(request, json!({"sessionId": "s1"})),
            ]
        })
        .await
        .unwrap_err();

        assert_eq!(error.to_string(), too_large().to_string());
    }

    #[tokio::test]
    async fn a_refused_session_is_an_error_that_says_why() {
        let error = open_with(|request| match request["method"].as_str() {
            Some("initialize") => vec![result(request, json!({}))],
            _ => vec![json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32000, "message": "signed out"}})],
        })
        .await
        .unwrap_err();

        assert!(error.to_string().contains("signed out"), "{error}");
    }

    #[tokio::test]
    async fn a_session_with_no_id_is_an_error() {
        let error = open_with(|request| vec![result(request, json!({}))])
            .await
            .unwrap_err();

        assert!(error.to_string().contains("sessionId"), "{error}");
    }
}
