//! What a live voice session is doing right now.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveState {
    Stopped,
    /// Talk/Start was pressed; socket/setup not finished yet.
    Connecting,
    Listening,
    Thinking,
    Working,
    Speaking,
}

impl LiveState {
    pub fn label(&self) -> &'static str {
        match self {
            LiveState::Stopped => "Stopped",
            LiveState::Connecting => "Connecting",
            LiveState::Listening => "Listening",
            LiveState::Thinking => "Thinking",
            LiveState::Working => "Working",
            LiveState::Speaking => "Speaking",
        }
    }
}
