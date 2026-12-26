mod classifier;
mod config;
mod process;
mod tmux;

use clap::{Parser, builder::NonEmptyStringValueParser};
use classifier::{State, classify, classify_progress, classify_title};
use process::{Presence, Processes};
use std::collections::HashMap;
use std::process::ExitCode;
use std::thread;
use std::time::Instant;
use tmux::{Socket, parse_snapshot};

#[derive(Debug, Parser)]
#[command(about = "Watch coding agent activity in tmux")]
struct Cli {
    /// Run one poll and exit.
    #[arg(long)]
    once: bool,

    /// Target a tmux server by socket name.
    #[arg(short = 'L', conflicts_with = "socket_path", value_parser = NonEmptyStringValueParser::new())]
    socket_name: Option<String>,

    /// Target a tmux server by socket path.
    #[arg(short = 'S', value_parser = NonEmptyStringValueParser::new())]
    socket_path: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Agent {
    Pi,
    ClaudeCode,
    Codex,
    Antigravity,
}

#[derive(Default)]
struct Observations {
    working: HashMap<String, (Agent, u32)>,
    osc_progress: HashMap<String, (Agent, u32)>,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tmux-agent-state: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), String> {
    let config = config::load()?;
    let spinner = &config.spinner_frames;
    let idle_icon = config.idle_icon();
    let socket = match (cli.socket_name, cli.socket_path) {
        (Some(name), _) => Socket::Name(name),
        (None, Some(path)) => Socket::Path(path),
        (None, None) => Socket::Default,
    };
    let mut observations = Observations::default();
    if cli.once {
        return poll(&socket, &mut observations, &spinner[0], idle_icon);
    }

    let interval = config.poll_interval();
    let mut last_error = None;
    let mut frame = 0;
    loop {
        let start = Instant::now();
        let error = poll(&socket, &mut observations, &spinner[frame], idle_icon).err();
        frame = (frame + 1) % spinner.len();
        if error != last_error
            && let Some(message) = &error
        {
            eprintln!("tmux-agent-state: {message}");
        }
        last_error = error;
        thread::sleep(interval.saturating_sub(start.elapsed()));
    }
}

fn poll(
    socket: &Socket,
    observations: &mut Observations,
    spinner: &str,
    idle_icon: Option<&str>,
) -> Result<(), String> {
    let previous = std::mem::take(observations);
    let list = socket.list()?;
    let snapshot = parse_snapshot(&list)?;
    let processes = Processes::snapshot()?;
    let mut errors = Vec::new();
    let mut finished = Vec::new();
    let mut session_states = HashMap::new();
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
                    previous.osc_progress.get(pane.id) == Some(&identity),
                );
                if progress.is_some() {
                    observations
                        .osc_progress
                        .insert(pane.id.to_owned(), identity);
                }
                let state = progress
                    .or_else(|| classify_title(agent, pane.title_state))
                    .unwrap_or_else(|| match socket.capture(pane.id) {
                        Ok(screen) => classify(agent, &screen),
                        Err(error) => {
                            errors.push(error);
                            State::Unknown
                        }
                    });
                match state {
                    State::Working => {
                        observations.working.insert(pane.id.to_owned(), identity);
                    }
                    State::Idle if previous.working.get(pane.id) == Some(&identity) => {
                        finished.push(pane);
                    }
                    State::Idle | State::Unknown => {}
                }
                Some(state)
            }
        };
        socket.sync_pane(
            pane,
            state.and_then(|s| s.label(spinner, idle_icon)),
            &mut errors,
        );
        if let Some(state) = state {
            for &session in &pane.sessions {
                let best = session_states.entry(session).or_insert(state);
                *best = (*best).max(state);
            }
        }
    }
    for (id, current) in snapshot.sessions {
        let desired = session_states
            .get(id)
            .and_then(|s| s.label(spinner, idle_icon));
        socket.sync_session(id, current, desired, &mut errors);
    }
    if !finished.is_empty() {
        socket.notify_finished(&finished, &mut errors);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn socket_selectors_conflict() {
        let error = Cli::try_parse_from(["watcher", "-L", "demo", "-S", "/tmp/socket"]).err();
        assert_eq!(
            error.map(|error| error.kind()),
            Some(ErrorKind::ArgumentConflict)
        );
    }

    #[test]
    fn socket_selectors_require_nonempty_values() {
        for selector in ["-L", "-S"] {
            for args in [vec!["watcher", selector], vec!["watcher", selector, ""]] {
                let error = Cli::try_parse_from(args).err();
                assert_eq!(
                    error.map(|error| error.kind()),
                    Some(ErrorKind::InvalidValue)
                );
            }
        }
    }
}
