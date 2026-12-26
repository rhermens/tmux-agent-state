mod claude;
mod pi;

use crate::Agent;

// Variant order defines session activity priority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Idle,
    Unknown,
    Working,
}

impl State {
    pub fn label<'a>(self, spinner: &'a str, idle_icon: &'a str) -> &'a str {
        match self {
            Self::Working => spinner,
            Self::Idle => idle_icon,
            Self::Unknown => "unknown",
        }
    }
}

pub fn classify_progress(progress: &str, previously_active: bool) -> Option<State> {
    match progress {
        "normal" | "indeterminate" => Some(State::Working),
        // tmux reports `hidden` both before any OSC progress and after a clear.
        "hidden" if previously_active => Some(State::Idle),
        _ => None,
    }
}

pub fn classify_title(agent: Agent, title_state: &str) -> Option<State> {
    match (agent, title_state) {
        (Agent::ClaudeCode, "working") => Some(State::Working),
        (Agent::ClaudeCode, "idle") => Some(State::Idle),
        _ => None,
    }
}

pub fn classify(agent: Agent, screen: &str) -> State {
    match agent {
        Agent::Pi => pi::classify(screen),
        Agent::ClaudeCode => claude::classify(screen),
    }
}
