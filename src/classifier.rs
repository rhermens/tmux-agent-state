mod claude;
mod composer;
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
    pub fn label<'a>(self, spinner: &'a str, idle_icon: Option<&'a str>) -> Option<&'a str> {
        match self {
            Self::Working => Some(spinner),
            Self::Idle => idle_icon,
            Self::Unknown => Some("unknown"),
        }
    }
}

pub fn classify_progress(agent: Agent, progress: &str, previously_active: bool) -> Option<State> {
    // Antigravity hides OSC progress during both active turns and idle.
    // Its indeterminate state represents voice capture, not an active turn.
    if agent == Agent::Antigravity {
        return None;
    }
    match progress {
        "normal" | "indeterminate" => Some(State::Working),
        // tmux reports `hidden` both before any OSC progress and after a clear.
        "hidden" if previously_active => Some(State::Idle),
        _ => None,
    }
}

pub fn classify_title(agent: Agent, title_state: &str) -> Option<State> {
    match (agent, title_state) {
        (Agent::ClaudeCode | Agent::Codex, "working") => Some(State::Working),
        (Agent::ClaudeCode, "idle") => Some(State::Idle),
        _ => None,
    }
}

pub fn classify(agent: Agent, screen: &str) -> State {
    match agent {
        Agent::Pi => pi::classify(screen),
        Agent::ClaudeCode => claude::classify(screen),
        Agent::Codex => composer::codex(screen),
        Agent::Antigravity => composer::antigravity(screen),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_uses_working_title_but_not_claude_idle_title() {
        assert_eq!(
            classify_title(Agent::Codex, "working"),
            Some(State::Working)
        );
        assert_eq!(classify_title(Agent::Codex, "idle"), None);
    }

    #[test]
    fn antigravity_voice_progress_does_not_count_as_agent_work() {
        assert_eq!(
            classify_progress(Agent::Antigravity, "indeterminate", false),
            None
        );
    }
}
