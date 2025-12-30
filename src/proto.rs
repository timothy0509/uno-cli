use crate::game::{Action, GameState, PlayerId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello { name: String },
    Start,
    Action(Action),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ServerMsg {
    Welcome { you: PlayerId },
    State(GameState),
    Error { message: String },
}
