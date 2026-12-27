use std::collections::{BTreeSet, HashMap};
use tmux_interface::{
    CapturePane, ListClients, ListPanes, SetHook, SetOption, ShowHooks, Tmux, TmuxCommand,
    TmuxCommands,
};

// Match titles inside tmux so titles containing delimiters never enter the pane list.
const PANE_FORMAT: &str = concat!(
    "#{pane_id}\t#{pane_pid}\t#{pane_dead}\t#{window_id}\t#{session_id}\t#{@agent_state}\t",
    "#{@agent_session_state}\t#{pane_pb_state}\t",
    "#{?#{m/r:^[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏◐◑◒◓] ,#{pane_title}},working,",
    "#{?#{m/r:^✳ ,#{pane_title}},idle,}}",
);
const STATE_OPTION: &str = "@agent_state";
const SESSION_STATE_OPTION: &str = "@agent_session_state";
const ACKNOWLEDGEMENT_HOOKS: [(&str, &str); 2] = [
    (
        "session-window-changed",
        r##"if-shell -F "#{&&:#{session_attached},#{==:#{@notify},1}}" "set-option -qwu @notify""##,
    ),
    (
        "client-session-changed",
        r##"if-shell -F "#{==:#{@session_notify},1}" "set-option -qu @session_notify" ; if-shell -F "#{==:#{@notify},1}" "set-option -qwu @notify""##,
    ),
];

#[derive(Default)]
pub enum Socket {
    #[default]
    Default,
    Name(String),
    Path(String),
}

pub struct Pane<'a> {
    pub id: &'a str,
    pub pid: u32,
    pub dead: bool,
    state: Option<&'a str>,
    pub progress: &'a str,
    pub title_state: &'a str,
    window: &'a str,
    pub sessions: Vec<&'a str>,
}

#[derive(Default)]
pub struct Snapshot<'a> {
    pub panes: Vec<Pane<'a>>,
    pub sessions: HashMap<&'a str, Option<&'a str>>,
}

impl Socket {
    fn run<'a>(&'a self, cmd: TmuxCommand<'a>, action: &str) -> Result<String, String> {
        self.output(Tmux::with_command(cmd), action)
    }

    fn output<'a>(&'a self, tmux: Tmux<'a>, action: &str) -> Result<String, String> {
        let tmux = match self {
            Self::Default => tmux,
            Self::Name(name) => tmux.socket_name(name.as_str()),
            Self::Path(path) => tmux.socket_path(path.as_str()),
        };
        let output = tmux
            .output()
            .map_err(|error| format!("{action}: {error}"))?
            .0;
        if !output.status.success() {
            return Err(format!(
                "{action}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn list_panes(&self) -> Result<String, String> {
        self.run(
            ListPanes::new().all().format(PANE_FORMAT).build(),
            "list panes",
        )
    }

    pub fn with_snapshot<T>(
        &self,
        use_snapshot: impl FnOnce(Snapshot<'_>) -> Result<T, String>,
    ) -> Result<T, String> {
        let list = self.list_panes()?;
        use_snapshot(Snapshot::try_parse_list(&list)?)
    }

    pub fn capture_pane(&self, id: &str) -> Result<String, String> {
        // With no -S/-E or -M, tmux captures the application's current grid, not history or copy mode.
        self.run(
            CapturePane::new().stdout().target_pane(id).build(),
            &format!("capture {id}"),
        )
    }

    pub fn animate<'a>(
        &'a self,
        panes: impl Iterator<Item = &'a str>,
        sessions: impl Iterator<Item = &'a str>,
        frame: &'a str,
    ) -> Result<(), String> {
        // Batch a frame's writes into one tmux invocation without reclassifying panes.
        let mut commands = TmuxCommands::new();
        for pane in panes {
            commands.push(
                SetOption::new()
                    .quiet()
                    .pane()
                    .target_pane(pane)
                    .option(STATE_OPTION)
                    .value(frame)
                    .build(),
            );
        }
        for session in sessions {
            commands.push(
                SetOption::new()
                    .quiet()
                    .target_pane(session)
                    .option(SESSION_STATE_OPTION)
                    .value(frame)
                    .build(),
            );
        }
        self.output(Tmux::with_commands(commands), "animate working labels")
            .map(|_| ())
    }

    pub fn sync_pane(&self, pane: &Pane<'_>, label: Option<&str>, errors: &mut Vec<String>) {
        self.sync_option(
            SetOption::new()
                .pane()
                .target_pane(pane.id)
                .option(STATE_OPTION),
            pane.state,
            label,
            &format!("update pane {}", pane.id),
            errors,
        );
    }

    pub fn sync_session(
        &self,
        id: &str,
        current: Option<&str>,
        label: Option<&str>,
        errors: &mut Vec<String>,
    ) {
        self.sync_option(
            SetOption::new()
                .target_pane(id)
                .option(SESSION_STATE_OPTION),
            current,
            label,
            &format!("update session {id}"),
            errors,
        );
    }

    fn sync_option(
        &self,
        cmd: SetOption<'_>,
        current: Option<&str>,
        desired: Option<&str>,
        action: &str,
        errors: &mut Vec<String>,
    ) {
        // Compare with tmux so a restart also clears stale options.
        if current == desired {
            return;
        }
        let cmd = match desired {
            Some(value) => cmd.value(value),
            None => cmd.unset(),
        };
        if let Err(error) = self.run(cmd.build(), action) {
            errors.push(error);
        }
    }

    pub fn notify_finished(&self, finished: &[&Pane<'_>], errors: &mut Vec<String>) {
        let clients = match self.run(
            ListClients::new()
                .format("#{window_id}\t#{session_id}")
                .build(),
            "list clients",
        ) {
            Ok(clients) => clients,
            Err(error) => {
                errors.push(error);
                return;
            }
        };
        let (active_windows, active_sessions): (BTreeSet<_>, BTreeSet<_>) = clients
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .unzip();
        let windows: BTreeSet<_> = finished
            .iter()
            .map(|pane| pane.window)
            .filter(|window| !active_windows.contains(window))
            .collect();
        let sessions: BTreeSet<_> = finished
            .iter()
            .flat_map(|pane| pane.sessions.iter().copied())
            .filter(|session| !active_sessions.contains(session))
            .collect();
        if windows.is_empty() && sessions.is_empty() {
            return;
        }

        self.install_acknowledgement_hooks(None, errors);
        let affected_sessions: BTreeSet<_> = finished
            .iter()
            .filter(|pane| windows.contains(pane.window))
            .flat_map(|pane| pane.sessions.iter().copied())
            .chain(sessions.iter().copied())
            .collect();
        for session in affected_sessions {
            self.install_acknowledgement_hooks(Some(session), errors);
        }

        for window in windows {
            let cmd = SetOption::new()
                .window()
                .target_pane(window)
                .option("@notify")
                .value("1");
            if let Err(error) = self.run(cmd.build(), &format!("notify window {window}")) {
                errors.push(error);
            }
        }
        for session in sessions {
            let cmd = SetOption::new()
                .target_pane(session)
                .option("@session_notify")
                .value("1");
            if let Err(error) = self.run(cmd.build(), &format!("notify session {session}")) {
                errors.push(error);
            }
        }
    }

    fn install_acknowledgement_hooks(&self, session: Option<&str>, errors: &mut Vec<String>) {
        let show = ShowHooks::new();
        let append = SetHook::new().append();
        let (show, append) = match session {
            Some(id) => (show.target_pane(id), append.target_session(id)),
            None => (show.global(), append.global()),
        };
        let hooks = match self.run(show.build(), "read acknowledgement hooks") {
            Ok(hooks) => hooks,
            Err(error) => {
                errors.push(error);
                return;
            }
        };
        for (name, command) in ACKNOWLEDGEMENT_HOOKS {
            let mut matching = hooks
                .lines()
                .filter_map(|line| {
                    let rest = line.strip_prefix(name)?;
                    if rest.is_empty() {
                        return Some("");
                    }
                    rest.strip_prefix('[')?
                        .split_once(']')
                        .map(|(_, cmd)| cmd.trim_start())
                })
                .peekable();
            // A session-local array shadows the global array. Only append locally if
            // that session already overrides this hook; otherwise use the global hook.
            if session.is_some() && matching.peek().is_none() {
                continue;
            }
            if !matching.any(|existing| existing == command)
                && let Err(error) = self.run(
                    append.clone().hook_name(name).command(command).build(),
                    &format!("append {name} acknowledgement hook"),
                )
            {
                errors.push(error);
            }
        }
    }
}

impl<'a> Snapshot<'a> {
    fn try_parse_list(list: &'a str) -> Result<Self, String> {
        let mut seen: HashMap<&str, usize> = HashMap::new();
        let mut snapshot = Snapshot::default();
        for line in list.lines() {
            let mut fields = line.splitn(9, '\t');
            let invalid = || "unexpected tmux list-panes output".to_owned();
            let id = fields
                .next()
                .filter(|s| {
                    s.strip_prefix('%')
                        .is_some_and(|n| n.parse::<u32>().is_ok())
                })
                .ok_or_else(invalid)?;
            let pid = fields
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or_else(invalid)?;
            let dead = match fields.next() {
                Some("0") => false,
                Some("1") => true,
                _ => return Err(invalid()),
            };
            let window = fields.next().ok_or_else(invalid)?;
            let session = fields.next().ok_or_else(invalid)?;
            let state = fields.next().ok_or_else(invalid)?;
            let session_state = fields.next().ok_or_else(invalid)?;
            let progress = fields.next().ok_or_else(invalid)?;
            let title_state = fields.next().ok_or_else(invalid)?;
            snapshot
                .sessions
                .entry(session)
                .or_insert_with(|| Some(session_state).filter(|s| !s.is_empty()));
            if let Some(&index) = seen.get(id) {
                snapshot.panes[index].sessions.push(session);
            } else {
                seen.insert(id, snapshot.panes.len());
                snapshot.panes.push(Pane {
                    id,
                    pid,
                    dead,
                    state: Some(state).filter(|s| !s.is_empty()),
                    progress,
                    title_state,
                    window,
                    sessions: vec![session],
                });
            }
        }
        Ok(snapshot)
    }
}
