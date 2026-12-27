mod classifier;
mod config;
mod poll;
mod process;
mod tmux;

use clap::{Parser, builder::NonEmptyStringValueParser};
use poll::{PollState, PollUpdates};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};
use tmux::{Snapshot, Socket};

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
    let mut poll_state = PollState::default();
    if cli.once {
        return socket.with_snapshot(|snapshot| {
            poll_snapshot(&socket, &snapshot, &mut poll_state, &spinner[0], idle_icon)
        });
    }

    let interval = config.poll_interval();
    let epoch = Instant::now();
    let mut next_poll = epoch;
    let mut previous_frame = spinner[0].as_str();
    let mut poll_error = None;
    let mut animation_error = None;
    loop {
        let now = Instant::now();
        let (index, next_frame) = spinner_frame(epoch, now, spinner.len());
        let frame = spinner[index].as_str();

        if now >= next_poll {
            report_error(
                &mut poll_error,
                socket.with_snapshot(|snapshot| {
                    poll_snapshot(&socket, &snapshot, &mut poll_state, frame, idle_icon)
                }),
            );
            next_poll = now + interval;
        } else if frame != previous_frame && poll_state.has_working_panes() {
            report_error(
                &mut animation_error,
                socket.animate(
                    poll_state.working_panes(),
                    poll_state.working_sessions(),
                    frame,
                ),
            );
        }
        previous_frame = frame;

        let wake = if spinner.len() > 1 && poll_state.has_working_panes() {
            next_poll.min(next_frame)
        } else {
            next_poll
        };
        thread::sleep(wake.saturating_duration_since(Instant::now()));
    }
}

fn spinner_frame(epoch: Instant, now: Instant, frames_count: usize) -> (usize, Instant) {
    // Use elapsed time to skip missed frames instead of accumulating timing drift.
    let period = Duration::from_secs(1).as_nanos();
    let phase = now.duration_since(epoch).as_nanos() % period;
    let count = frames_count as u128;
    let index = phase * count / period;
    let next_phase = ((index + 1) * period).div_ceil(count);
    let until_next = Duration::from_nanos((next_phase - phase) as u64);
    (index as usize, now + until_next)
}

fn report_error(last: &mut Option<String>, result: Result<(), String>) {
    let error = result.err();
    if error != *last
        && let Some(message) = &error
    {
        eprintln!("tmux-agent-state: {message}");
    }
    *last = error;
}

fn poll_snapshot(
    socket: &Socket,
    snapshot: &Snapshot<'_>,
    poll_state: &mut PollState,
    spinner: &str,
    idle_icon: Option<&str>,
) -> Result<(), String> {
    let PollUpdates {
        pane_states,
        session_states,
        finished,
        capture_errors: mut errors,
    } = poll_state.update(&snapshot, |id| socket.capture_pane(id))?;

    for (pane, state) in pane_states {
        let desired = state.and_then(|s| s.label(spinner, idle_icon));
        socket.sync_pane(pane, desired, &mut errors);
    }
    for (&id, &current) in &snapshot.sessions {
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
    fn frame_count_changes_speed_but_not_loop_duration() {
        let epoch = Instant::now();
        for (count, first_frame_ms) in [(4, 250), (10, 100)] {
            let first_deadline = epoch + Duration::from_millis(first_frame_ms);
            let end_of_loop = epoch + Duration::from_secs(1);
            assert_eq!(spinner_frame(epoch, epoch, count), (0, first_deadline));
            assert_eq!(
                spinner_frame(epoch, end_of_loop - Duration::from_nanos(1), count),
                (count - 1, end_of_loop)
            );
            assert_eq!(
                spinner_frame(epoch, end_of_loop, count),
                (0, first_deadline + Duration::from_secs(1))
            );
        }
    }

    #[test]
    fn frame_deadline_rounds_up_when_a_loop_cannot_be_divided_exactly() {
        let epoch = Instant::now();
        let deadline = epoch + Duration::from_nanos(333_333_334);
        assert_eq!(
            spinner_frame(epoch, deadline - Duration::from_nanos(1), 3),
            (0, deadline)
        );
        assert_eq!(spinner_frame(epoch, deadline, 3).0, 1);
    }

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
