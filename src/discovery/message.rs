use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Message {
    Announce { port: u16 },
}

impl Message {
    pub fn port(&self) -> u16 {
        match self {
            Message::Announce { port } => *port,
        }
    }
}
