//! The `session/<id>` stream: a session's ACP messages in a numbered envelope.
//!
//! The session host numbers what it logs from 1. A client subscribes from the
//! number after the last one it holds, and the host answers with what it has
//! logged from there, then `caught_up`, then each entry as it is logged. The
//! ACP inside an entry is the agent's JSON-RPC message as it was sent; nothing
//! here reads it.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The revision of ACP a session host speaks, as it names it when a client
/// subscribes: the protocol's major version and the SDK release it is built
/// with, since v2 changes between SDK releases until it is stable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcpRevision {
    pub protocol: u32,
    pub sdk: String,
}

/// One entry of a session's log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Its place in the session's log, from 1. It never repeats and never
    /// skips, across suspension and across a restarted session host.
    pub seq: u64,
    /// When it was logged, in milliseconds since the Unix epoch.
    pub at: u64,
    /// The ACP JSON-RPC message, as the agent sent it.
    pub acp: Value,
}

/// What a client says on a session's stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SessionRequest {
    /// The log from `from` on, then each entry as it is logged.
    Subscribe { from: u64 },
    /// An ACP JSON-RPC message for the agent: a request, a notification, or
    /// the response to one of the agent's requests.
    Acp { acp: Value },
    /// Ends the session: its agent is stopped and every client's stream
    /// ends. The log stays.
    Stop,
    /// Whether the agent waits on the user, answered at once and needing no
    /// subscription: what a list of sessions shows of each.
    Status,
}

/// What a session host says on a session's stream.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SessionReply {
    /// The first reply to a subscription: the revision of ACP the entries
    /// that follow are written in, and the agent's id of the session the host
    /// opened, which ACP requests about it name.
    Hello {
        acp: AcpRevision,
        session: String,
    },
    Entry(Entry),
    /// The log no longer holds entries before `first`: the client starts
    /// over from there.
    Truncated {
        first: u64,
    },
    /// Every entry the log held when the subscription began has been sent,
    /// up to `last` (0 for none); what follows arrives as it is logged.
    CaughtUp {
        last: u64,
    },
    /// An ACP JSON-RPC message for this client alone: the response to a
    /// request it sent. Responses are not logged; what they change reaches
    /// every client as an entry.
    Acp {
        acp: Value,
    },
    /// The client answered the agent's request `id` after another client
    /// had; the agent took the first answer, and this one went nowhere.
    AlreadyAnswered {
        id: Value,
    },
    /// The answer to `status`: whether a request of the agent's waits for an
    /// answer, and the last entry logged (0 for none).
    Status {
        waiting: bool,
        last: u64,
    },
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn round_trip_reply(reply: SessionReply, wire: Value) {
        assert_eq!(serde_json::to_value(&reply).unwrap(), wire);
        assert_eq!(serde_json::from_value::<SessionReply>(wire).unwrap(), reply);
    }

    #[test]
    fn the_status_is_asked_without_subscribing_and_says_whether_the_agent_waits() {
        round_trip_request(SessionRequest::Status, json!({"op": "status"}));
        round_trip_reply(
            SessionReply::Status {
                waiting: true,
                last: 9,
            },
            json!({"op": "status", "waiting": true, "last": 9}),
        );
    }

    #[test]
    fn stopping_asks_for_nothing_more() {
        round_trip_request(SessionRequest::Stop, json!({"op": "stop"}));
    }

    fn round_trip_request(request: SessionRequest, wire: Value) {
        assert_eq!(serde_json::to_value(&request).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<SessionRequest>(wire).unwrap(),
            request
        );
    }

    #[test]
    fn a_late_answer_names_the_request_it_came_too_late_for() {
        round_trip_reply(
            SessionReply::AlreadyAnswered { id: json!("p1") },
            json!({"op": "already_answered", "id": "p1"}),
        );
    }

    #[test]
    fn an_entry_carries_the_agent_s_message_untouched_with_its_place_and_time() {
        let acp = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"x": 1}});
        round_trip_reply(
            SessionReply::Entry(Entry {
                seq: 7,
                at: 1_700_000_000_000,
                acp: acp.clone(),
            }),
            json!({"op": "entry", "seq": 7, "at": 1_700_000_000_000u64, "acp": acp}),
        );
    }

    #[test]
    fn hello_names_the_protocol_the_sdk_release_and_the_agent_s_session() {
        round_trip_reply(
            SessionReply::Hello {
                acp: AcpRevision {
                    protocol: 2,
                    sdk: "5.6.1".into(),
                },
                session: "sess-1".into(),
            },
            json!({"op": "hello", "acp": {"protocol": 2, "sdk": "5.6.1"}, "session": "sess-1"}),
        );
    }

    #[test]
    fn the_catch_up_ends_with_the_last_seq_sent() {
        round_trip_reply(
            SessionReply::CaughtUp { last: 0 },
            json!({"op": "caught_up", "last": 0}),
        );
    }

    #[test]
    fn truncation_names_the_first_seq_still_held() {
        round_trip_reply(
            SessionReply::Truncated { first: 120 },
            json!({"op": "truncated", "first": 120}),
        );
    }

    #[test]
    fn a_response_to_one_client_goes_outside_the_log() {
        let acp = json!({"jsonrpc": "2.0", "id": 3, "result": {}});
        round_trip_reply(
            SessionReply::Acp { acp: acp.clone() },
            json!({"op": "acp", "acp": acp}),
        );
    }

    #[test]
    fn a_client_subscribes_from_the_seq_after_the_last_it_holds() {
        round_trip_request(
            SessionRequest::Subscribe { from: 8 },
            json!({"op": "subscribe", "from": 8}),
        );
    }

    #[test]
    fn a_client_s_acp_message_is_carried_untouched() {
        let acp = json!({"jsonrpc": "2.0", "id": 1, "method": "session/prompt", "params": {}});
        round_trip_request(
            SessionRequest::Acp { acp: acp.clone() },
            json!({"op": "acp", "acp": acp}),
        );
    }

    #[test]
    fn an_unknown_op_is_refused() {
        assert!(serde_json::from_value::<SessionRequest>(json!({"op": "dance"})).is_err());
    }
}
