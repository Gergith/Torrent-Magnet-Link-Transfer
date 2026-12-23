use crate::store::{Kind, Status};
use serde::{Deserialize, Serialize};

pub const PROTOCOL: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    /// First message from the sending computer.
    Hello {
        protocol: u32,
        name: String,
        pairing: bool,
    },
    /// The receiver's answer to a paired computer.
    Welcome {
        name: String,
    },
    Reject {
        reason: String,
    },

    PairStart {
        spake: String,
    },
    PairReply {
        spake: String,
        confirm: String,
    },
    PairConfirm {
        confirm: String,
    },
    PairDone {
        name: String,
    },

    Item {
        id: String,
        kind: Kind,
        name: String,
        data: String,
        created_at: u64,
    },
    Status {
        id: String,
        status: Status,
        error: Option<String>,
    },
    /// Ask the receiver to open an item again.
    Reopen {
        id: String,
    },
    Delete {
        id: String,
    },
    DeleteAck {
        id: String,
    },
    Ping,
    Pong,
}
