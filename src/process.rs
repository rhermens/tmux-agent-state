use crate::Agent;
use std::collections::{HashMap, HashSet};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

#[derive(Debug, PartialEq, Eq)]
pub enum Presence {
    Absent,
    Ambiguous,
    Agent(Agent, u32),
}

#[derive(Default)]
pub struct Processes {
    agents: HashMap<u32, Agent>,
    children: HashMap<u32, Vec<u32>>,
}

impl Processes {
    pub fn snapshot() -> Result<Self, String> {
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .without_tasks()
                .with_cmd(UpdateKind::Always),
        );
        if system.processes().is_empty() {
            return Err("empty process snapshot".into());
        }

        let mut processes = Self::default();
        for process in system.processes().values() {
            processes.record(
                process.pid().as_u32(),
                process.parent().map(|pid| pid.as_u32()),
                process.status(),
                process.name().to_str().unwrap_or_default(),
                process
                    .cmd()
                    .iter()
                    .map(|arg| arg.to_str().unwrap_or_default()),
            );
        }
        Ok(processes)
    }

    fn record<'a>(
        &mut self,
        pid: u32,
        parent: Option<u32>,
        status: ProcessStatus,
        name: &str,
        args: impl Iterator<Item = &'a str>,
    ) {
        if let Some(parent) = parent {
            self.children.entry(parent).or_default().push(pid);
        }
        if !matches!(status, ProcessStatus::Zombie | ProcessStatus::Dead)
            && let Some(agent) = agent_kind(name, args)
        {
            self.agents.insert(pid, agent);
        }
    }

    pub fn presence(&self, pane_pid: u32) -> Presence {
        let mut stack = vec![pane_pid];
        let mut visited = HashSet::new();
        let mut presence = Presence::Absent;
        while let Some(pid) = stack.pop() {
            if !visited.insert(pid) {
                continue;
            }
            if let Some(&agent) = self.agents.get(&pid) {
                if presence != Presence::Absent {
                    return Presence::Ambiguous;
                }
                presence = Presence::Agent(agent, pid);
                // Ignore other agents launched by this agent or its tools.
            } else if let Some(children) = self.children.get(&pid) {
                stack.extend(children);
            }
        }
        presence
    }
}

fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn named_agent(name: &str) -> Option<Agent> {
    match name {
        "pi" => Some(Agent::Pi),
        "claude" | ".claude-wrapped" => Some(Agent::ClaudeCode),
        "codex" | ".codex-wrapped" => Some(Agent::Codex),
        "agy" | ".agy-wrapped" => Some(Agent::Antigravity),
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
        "codex.js"
            if script == "@openai/codex/bin/codex.js"
                || script.ends_with("/@openai/codex/bin/codex.js") =>
        {
            Some(Agent::Codex)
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
    if args
        .peek()
        .is_some_and(|command| noninteractive_command(agent, command))
    {
        return None;
    }
    while let Some(arg) = args.next() {
        match (agent, arg) {
            (_, "--") => break,
            (_, "-h" | "--help" | "-v" | "-V" | "--version") => return None,
            (Agent::Pi | Agent::ClaudeCode | Agent::Antigravity, "-p" | "--print") => {
                return None;
            }
            (Agent::Antigravity, "--prompt" | "--hub") => return None,
            (Agent::Pi, "--export" | "--list-models" | "--mode=json" | "--mode=rpc") => {
                return None;
            }
            (Agent::Pi, "--mode") if matches!(args.next(), Some("json" | "rpc")) => return None,
            _ => {}
        }
    }
    Some(agent)
}

fn noninteractive_command(agent: Agent, command: &str) -> bool {
    match agent {
        Agent::Pi => false,
        Agent::ClaudeCode => matches!(
            command,
            "auth"
                | "doctor"
                | "mcp"
                | "plugin"
                | "plugins"
                | "install"
                | "update"
                | "upgrade"
                | "setup-token"
        ),
        Agent::Codex => matches!(
            command,
            "exec"
                | "e"
                | "review"
                | "login"
                | "logout"
                | "mcp"
                | "mcp-server"
                | "plugin"
                | "app-server"
                | "exec-server"
                | "remote-control"
                | "completion"
                | "update"
                | "doctor"
                | "sandbox"
                | "debug"
                | "queue"
                | "archive"
                | "delete"
                | "unarchive"
                | "migrate-rollouts"
                | "migrate-nfs-db"
                | "features"
                | "help"
        ),
        Agent::Antigravity => matches!(
            command,
            "acp"
                | "agent"
                | "agents"
                | "changelog"
                | "conversations"
                | "help"
                | "install"
                | "login"
                | "logout"
                | "mcp"
                | "mic-serve"
                | "models"
                | "plugin"
                | "plugins"
                | "remote-control"
                | "server"
                | "update"
                | "usage"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sleeping(processes: &mut Processes, pid: u32, parent: u32, name: &str, args: &[&str]) {
        processes.record(
            pid,
            Some(parent),
            ProcessStatus::Sleep,
            name,
            args.iter().copied(),
        );
    }

    #[test]
    fn finds_pi_below_shell_and_wrapper() {
        let mut processes = Processes::default();
        sleeping(&mut processes, 11, 10, "wrapper", &["/bin/wrapper"]);
        sleeping(
            &mut processes,
            12,
            11,
            "node",
            &["node", "/path with spaces/pi-coding-agent/dist/cli.js"],
        );
        sleeping(&mut processes, 13, 12, "pi", &["pi"]);

        assert_eq!(processes.presence(10), Presence::Agent(Agent::Pi, 12));
        assert_eq!(processes.presence(12), Presence::Agent(Agent::Pi, 12));
    }

    #[test]
    fn finds_native_and_npm_claude_code_below_shells() {
        let mut processes = Processes::default();
        sleeping(&mut processes, 11, 10, ".claude-wrapped", &["/bin/claude"]);
        sleeping(
            &mut processes,
            21,
            20,
            "node",
            &[
                "node",
                "/usr/lib/node_modules/@anthropic-ai/claude-code/cli.js",
            ],
        );

        assert_eq!(
            processes.presence(10),
            Presence::Agent(Agent::ClaudeCode, 11)
        );
        assert_eq!(
            processes.presence(20),
            Presence::Agent(Agent::ClaudeCode, 21)
        );
    }

    #[test]
    fn recognizes_interactive_codex_and_antigravity() {
        for (name, args, agent) in [
            ("codex", &["codex", "-p", "work"][..], Agent::Codex),
            (
                "node",
                &["node", "/usr/lib/node_modules/@openai/codex/bin/codex.js"],
                Agent::Codex,
            ),
            ("agy", &["agy", "--no-server"], Agent::Antigravity),
        ] {
            assert_eq!(agent_kind(name, args.iter().copied()), Some(agent));
        }
    }

    #[test]
    fn ignores_codex_and_antigravity_commands_without_a_tui() {
        for (name, args) in [
            ("codex", &["codex", "exec", "hi"][..]),
            ("codex", &["codex", "app-server"]),
            ("agy", &["agy", "server", "run"]),
            ("agy", &["agy", "--prompt", "hi"]),
            ("agy", &["agy", "--hub"]),
        ] {
            assert_eq!(agent_kind(name, args.iter().copied()), None);
        }
    }

    #[test]
    fn ignores_headless_and_unrelated_commands() {
        let mut processes = Processes::default();
        for (index, (name, args)) in [
            ("claude", &["claude", "--print", "hi"][..]),
            ("claude", &["claude", "mcp", "serve"]),
            ("grep", &["grep", "claude"]),
            ("node", &["node", "/tmp/other/cli.js", "claude"]),
            ("pi", &["pi", "--mode", "rpc"]),
            ("pi", &["pi", "-p", "hi"]),
        ]
        .into_iter()
        .enumerate()
        {
            sleeping(&mut processes, 11 + index as u32, 10, name, args);
        }
        assert_eq!(processes.presence(10), Presence::Absent);
    }

    #[test]
    fn ignores_zombies_but_matches_suspended_agents() {
        let mut processes = Processes::default();
        processes.record(
            11,
            Some(10),
            ProcessStatus::Zombie,
            "claude",
            ["claude"].into_iter(),
        );
        processes.record(12, Some(10), ProcessStatus::Stop, "pi", ["pi"].into_iter());
        assert_eq!(processes.presence(10), Presence::Agent(Agent::Pi, 12));
        assert_eq!(processes.presence(99), Presence::Absent);
    }

    #[test]
    fn two_agent_branches_are_ambiguous() {
        let mut processes = Processes::default();
        sleeping(&mut processes, 11, 10, "pi", &["pi"]);
        sleeping(&mut processes, 12, 10, "claude", &["claude"]);
        assert_eq!(processes.presence(10), Presence::Ambiguous);
    }
}
