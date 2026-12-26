use crate::Agent;
use std::collections::{HashMap, HashSet};
use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
pub enum Presence {
    Absent,
    Obscured,
    Foreground(Agent, u32),
}

#[derive(Default)]
pub struct Processes {
    by_pid: HashMap<u32, Process>,
    children: HashMap<u32, Vec<u32>>,
}

struct Process {
    tty: String,
    agent: Option<Agent>,
    foreground: bool,
    alive: bool,
}

impl Processes {
    pub fn snapshot() -> Result<Self, String> {
        let output = Command::new("ps")
            .args([
                "-ww",
                "-e",
                "-o",
                "pid=,ppid=,pgid=,tpgid=,stat=,tty=,comm=,args=",
            ])
            .output()
            .map_err(|error| format!("run ps: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "ps failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Self::parse(&String::from_utf8_lossy(&output.stdout))
    }

    fn parse(snapshot: &str) -> Result<Self, String> {
        let mut processes = Self::default();
        for line in snapshot.lines().filter(|line| !line.trim().is_empty()) {
            let mut fields = line.split_whitespace();
            let (Some(pid), Some(ppid), Some(pgid), Some(tpgid), Some(stat), Some(tty), Some(comm)) = (
                fields.next().and_then(|s| s.parse::<u32>().ok()),
                fields.next().and_then(|s| s.parse::<u32>().ok()),
                fields.next().and_then(|s| s.parse::<i32>().ok()),
                fields.next().and_then(|s| s.parse::<i32>().ok()),
                fields.next(),
                fields.next(),
                fields.next(),
            ) else {
                return Err("unexpected ps output".into());
            };
            processes.by_pid.insert(
                pid,
                Process {
                    tty: tty.into(),
                    agent: agent_kind(comm, fields),
                    foreground: pgid > 0 && pgid == tpgid && !stat.starts_with(['T', 't']),
                    alive: !stat.starts_with(['Z', 'X', 'x']),
                },
            );
            processes.children.entry(ppid).or_default().push(pid);
        }
        if processes.by_pid.is_empty() {
            return Err("empty ps snapshot".into());
        }
        Ok(processes)
    }

    pub fn presence(&self, pane_pid: u32) -> Presence {
        let Some(root) = self.by_pid.get(&pane_pid).filter(|root| root.tty != "?") else {
            return Presence::Absent;
        };
        let mut stack = vec![pane_pid];
        let mut visited = HashSet::new();
        let mut found = false;
        let mut foreground = None;
        let mut multiple_foreground = false;
        while let Some(pid) = stack.pop() {
            if !visited.insert(pid) {
                continue;
            }
            let process = &self.by_pid[&pid];
            if process.alive
                && process.tty == root.tty
                && let Some(agent) = process.agent
            {
                found = true;
                if process.foreground && foreground.replace((agent, pid)).is_some() {
                    multiple_foreground = true;
                }
                // Ignore another agent invoked by an already identified agent or its tools.
                continue;
            }
            if let Some(children) = self.children.get(&pid) {
                stack.extend(children);
            }
        }
        match (found, foreground, multiple_foreground) {
            (_, Some((agent, pid)), false) => Presence::Foreground(agent, pid),
            (true, _, _) => Presence::Obscured,
            (false, _, _) => Presence::Absent,
        }
    }
}

fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn named_agent(name: &str) -> Option<Agent> {
    match name {
        "pi" => Some(Agent::Pi),
        "claude" | ".claude-wrapped" => Some(Agent::ClaudeCode),
        _ => None,
    }
}

fn script_agent(script: &str) -> Option<Agent> {
    named_agent(basename(script)).or_else(|| match basename(script) {
        "cli.js" if script.contains("/pi-coding-agent/") || script.contains("/pi-monorepo/") => {
            Some(Agent::Pi)
        }
        "cli.js"
            if script == "@anthropic-ai/claude-code/cli.js"
                || script.ends_with("/@anthropic-ai/claude-code/cli.js") =>
        {
            Some(Agent::ClaudeCode)
        }
        _ => None,
    })
}

fn agent_kind<'a>(comm: &str, mut args: impl Iterator<Item = &'a str>) -> Option<Agent> {
    let executable = args.next().unwrap_or_default();
    let agent = match named_agent(comm).or_else(|| named_agent(basename(executable))) {
        Some(agent) => agent,
        None if matches!(comm, "node" | "nodejs" | "bun") => script_agent(args.next()?)?,
        None => return None,
    };

    let mut args = args.peekable();
    if agent == Agent::ClaudeCode
        && matches!(
            args.peek(),
            Some(
                &("auth"
                    | "doctor"
                    | "mcp"
                    | "plugin"
                    | "plugins"
                    | "install"
                    | "update"
                    | "upgrade"
                    | "setup-token")
            )
        )
    {
        return None;
    }
    while let Some(arg) = args.next() {
        match (agent, arg) {
            (_, "--") => break,
            (_, "-p" | "--print" | "-h" | "--help" | "-v" | "--version") => return None,
            (Agent::Pi, "--export" | "--list-models" | "--mode=json" | "--mode=rpc") => {
                return None;
            }
            (Agent::Pi, "--mode") if matches!(args.next(), Some("json" | "rpc")) => return None,
            _ => {}
        }
    }
    Some(agent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pi_below_shell_and_wrapper() {
        let processes = Processes::parse(
            "\
10 1 10 12 Ss pts/0 zsh zsh
11 10 12 12 S+ pts/0 wrapper /bin/wrapper
12 11 12 12 Sl+ pts/0 node node /lib/pi-coding-agent/dist/cli.js
13 12 12 12 Sl+ pts/0 pi pi\n",
        )
        .unwrap();
        assert_eq!(processes.presence(10), Presence::Foreground(Agent::Pi, 12));
        assert_eq!(processes.presence(12), Presence::Foreground(Agent::Pi, 12));
    }

    #[test]
    fn finds_native_and_npm_claude_code_below_shells() -> Result<(), String> {
        let processes = Processes::parse(
            "\
10 1 10 10 Ss+ pts/0 zsh zsh
11 10 10 10 Sl+ pts/0 .claude-wrapped /etc/profiles/per-user/roy/bin/claude
20 1 20 21 Ss pts/1 zsh zsh
21 20 21 21 Sl+ pts/1 node node /usr/lib/node_modules/@anthropic-ai/claude-code/cli.js
30 1 30 32 Ss pts/2 zsh zsh
31 30 31 32 S pts/2 pi pi
32 30 32 32 Sl+ pts/2 claude claude\n",
        )?;
        for (pid, agent_pid) in [(10, 11), (20, 21), (30, 32)] {
            assert_eq!(
                processes.presence(pid),
                Presence::Foreground(Agent::ClaudeCode, agent_pid)
            );
        }
        Ok(())
    }

    #[test]
    fn ignores_headless_and_unrelated_claude_commands() -> Result<(), String> {
        let processes = Processes::parse(
            "\
10 1 10 10 Ss+ pts/0 zsh zsh
11 10 10 10 Sl+ pts/0 claude claude --print hi
12 10 10 10 S+ pts/0 claude claude mcp serve
13 10 10 10 S+ pts/0 grep grep claude
14 10 10 10 S+ pts/0 node node /tmp/other/cli.js claude\n",
        )?;
        assert_eq!(processes.presence(10), Presence::Absent);
        Ok(())
    }

    #[test]
    fn ignores_command_text_zombies_and_other_terminals() {
        let processes = Processes::parse(
            "\
10 1 10 10 Ss+ pts/0 zsh zsh
11 10 10 10 S+ pts/0 grep grep pi
12 10 10 10 Z+ pts/0 pi [pi] <defunct>
13 10 13 13 Sl+ pts/1 pi pi
14 10 10 10 Sl+ pts/0 pi pi --mode rpc
15 10 10 10 Sl+ pts/0 pi pi -p hi\n",
        )
        .unwrap();
        assert_eq!(processes.presence(10), Presence::Absent);
        assert_eq!(processes.presence(99), Presence::Absent);
    }

    #[test]
    fn treats_background_and_stopped_pi_as_obscured() {
        let processes = Processes::parse(
            "\
10 1 10 10 Ss+ pts/0 zsh zsh
11 10 11 10 Sl pts/0 pi pi
20 1 20 21 Ss pts/1 zsh zsh
21 20 21 21 Tl+ pts/1 pi pi\n",
        )
        .unwrap();
        assert_eq!(processes.presence(10), Presence::Obscured);
        assert_eq!(processes.presence(20), Presence::Obscured);
    }
}
