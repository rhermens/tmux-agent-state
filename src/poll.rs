use crate::Agent;
use crate::classifier::{State, classify, classify_progress, classify_title};
use crate::process::{Presence, Processes};
use crate::tmux::{Pane, Snapshot};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct PollState {
    working: HashMap<String, (Agent, u32)>,
    working_sessions: Vec<String>,
    osc_progress: HashMap<String, (Agent, u32)>,
}

pub(super) struct PollUpdates<'a> {
    pub(super) pane_states: Vec<(&'a Pane<'a>, Option<State>)>,
    pub(super) session_states: HashMap<&'a str, State>,
    pub(super) finished: Vec<&'a Pane<'a>>,
    pub(super) capture_errors: Vec<String>,
}

impl PollState {
    pub(super) fn has_working_panes(&self) -> bool {
        !self.working.is_empty()
    }

    pub(super) fn working_panes(&self) -> impl Iterator<Item = &str> {
        self.working.keys().map(String::as_str)
    }

    pub(super) fn working_sessions(&self) -> impl Iterator<Item = &str> {
        self.working_sessions.iter().map(String::as_str)
    }

    pub(super) fn update<'a>(
        &mut self,
        snapshot: &'a Snapshot<'a>,
        mut capture: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<PollUpdates<'a>, String> {
        let processes = Processes::snapshot()?;
        let mut next = Self::default();
        let mut pane_states = Vec::with_capacity(snapshot.panes.len());
        let mut session_states = HashMap::new();
        let mut finished = Vec::new();
        let mut capture_errors = Vec::new();
        for pane in &snapshot.panes {
            let presence = if pane.dead {
                Presence::Absent
            } else {
                processes.presence(pane.pid)
            };
            let state = match presence {
                Presence::Absent => None,
                Presence::Ambiguous => Some(State::Unknown),
                Presence::Agent(agent, pid) => {
                    let identity = (agent, pid);
                    let progress = classify_progress(
                        agent,
                        pane.progress,
                        self.osc_progress.get(pane.id) == Some(&identity),
                    );
                    if progress.is_some() {
                        next.osc_progress.insert(pane.id.to_owned(), identity);
                    }
                    let state = progress
                        .or_else(|| classify_title(agent, pane.title_state))
                        .unwrap_or_else(|| match capture(pane.id) {
                            Ok(screen) => classify(agent, &screen),
                            Err(error) => {
                                capture_errors.push(error);
                                State::Unknown
                            }
                        });
                    match state {
                        State::Working => {
                            next.working.insert(pane.id.to_owned(), identity);
                        }
                        State::Idle if self.working.get(pane.id) == Some(&identity) => {
                            finished.push(pane);
                        }
                        State::Idle | State::Unknown => {}
                    }
                    Some(state)
                }
            };
            pane_states.push((pane, state));
            if let Some(state) = state {
                for &session in &pane.sessions {
                    let best = session_states.entry(session).or_insert(state);
                    *best = (*best).max(state);
                }
            }
        }
        for (&id, &state) in &session_states {
            if state == State::Working {
                next.working_sessions.push(id.to_owned());
            }
        }
        *self = next;
        Ok(PollUpdates {
            pane_states,
            session_states,
            finished,
            capture_errors,
        })
    }
}
