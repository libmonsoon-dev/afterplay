//! Wire format for the `/api/v1/sync` websocket.
//!
//! The protocol is intentionally small: peers greet each other, then each side
//! asks for every change the other has produced since a given database version.
//! Changes are cr-sqlite change-log rows and are applied verbatim.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A single message exchanged over the sync websocket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncMessage {
    /// Opening handshake, sent by both ends as soon as the socket is up.
    Hello { peer_id: Uuid, site_id: Vec<u8> },
    /// Ask the remote end for its changes newer than `since`.
    ChangesRequest { since: i64 },
    /// Response to [`SyncMessage::ChangesRequest`].
    Changes { changes: Vec<Change> },
    /// Liveness probe.
    Ping,
    /// Liveness reply.
    Pong,
}

/// One row of the `crsql_changes` change log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub table: String,
    pub pk: Vec<u8>,
    pub cid: String,
    pub val: SyncValue,
    pub col_version: i64,
    pub db_version: i64,
    pub site_id: Vec<u8>,
    pub cl: i64,
    pub seq: i64,
}

/// A dynamically typed SQLite value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SyncValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl SyncMessage {
    pub fn decode(bytes: &[u8]) -> anyhow::Result<Self> {
        Ok(serde_json::from_slice(bytes)?)
    }

    pub fn encode(&self) -> anyhow::Result<String> {
        Ok(serde_json::to_string(self)?)
    }
}
