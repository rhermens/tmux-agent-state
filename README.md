# tmux-agent-state

A plugin-free Rust watcher for Pi, Claude Code, Codex CLI, and Antigravity CLI (`agy`) activity in native tmux `choose-tree`. It writes activity and completion markers directly to tmux without sending keys to agents or requiring extensions.

## Run

Build with Rust 1.88 or later. Run on the same Linux or macOS host as tmux, with `tmux` on `PATH`. Tested on Linux with tmux 3.8a, Pi 1.11.0, and Claude Code 2.1.358.

```sh
cargo build --release --locked
./target/release/tmux-agent-state
```

Run one watcher per tmux server. By default, it polls about once per second. Without a socket flag it uses tmux's normal server selection. Use `--once` to run a single poll and exit.

To try it on an isolated server:

```sh
tmux -L agent-state-test -f /dev/null new-session -d -s demo
./target/release/tmux-agent-state -L agent-state-test
```

Attach from another terminal with `tmux -L agent-state-test attach -t demo`, then start `pi` or `claude` normally. Stop the watcher and run `tmux -L agent-state-test kill-server` when done. Use `-S /path/to/socket` to select a socket by path instead.

## Run with Home Manager

Add this flake as an input named `tmux-agent-state`. In your Home Manager configuration, import the module and enable the service:

```nix
{
  imports = [ inputs.tmux-agent-state.homeManagerModules.default ];
  services.tmux-agent-state.enable = true;
}
```

This starts a systemd user service on Linux or a launchd agent on macOS. Both watch the default tmux server. Use the service instead of a manually started watcher for that server. The service reads the same TOML configuration and leaves your tmux bindings unchanged.

To build without enabling the service, run `nix build path:.` from the checkout. The flake provides packages for Linux (x86-64 and ARM64) and Apple silicon macOS.

## Configure the watcher

The bundled [`config.toml`](config.toml) uses a pulse (`⁘` → `⁙` → `·` → `⁙`). To customize it, copy the file to `~/.config/tmux-agent-state/config.toml`. If you set `XDG_CONFIG_HOME`, use that directory instead of `~/.config`.

- `poll_interval_ms`: Positive integer milliseconds between polls. The default is `1000`.
- `use_idle_icon`: Set to `true` to show idle labels. The default is `false`.
- `idle_icon`: Icon to show when `use_idle_icon` is `true`. The default is `○`.
- `spinner_frames`: Nonempty array of working icons. No frame may match `idle_icon`.

Use one visible, single-column character other than `;` for the idle icon and each spinner frame. Omitted settings use the bundled defaults. Restart the watcher to apply changes.

## Configure tmux

The working animation completes one loop per second, regardless of `poll_interval_ms`. The default four-frame pulse runs at 4 FPS. `@agent_state` shows `unknown` when the watcher cannot classify the pane. With `--once`, it shows the first frame for a working agent.

When `use_idle_icon` is `false`, the watcher unsets `@agent_state` for idle panes and `@agent_session_state` for idle sessions. Completion notifications still work.

1. Add this to `~/.config/tmux/tmux.conf` (or `~/.tmux.conf` if that is the file you use):

   ```tmux
   # Session activity is calculated by tmux-agent-state.
   set -g @tree-session-activity '#{?#{!=:#{@agent_session_state},},[#{@agent_session_state}] ,}'
   set -g @agent-tree-format '#{?pane_format,#{pane_current_command}#{?#{!=:#{@agent_state},}, [#{@agent_state}],},window_format,#{?@notify,[#{@notify}] ,}#{window_name}#{?#{==:#{window_panes},1},#{?#{!=:#{@agent_state},}, [#{@agent_state}],},},#{?@session_notify,[#{@session_notify}] ,}#{E:@tree-session-activity}#{session_windows} windows}'
   bind A choose-tree -Z -O activity -F '#{E:@agent-tree-format}'
   ```

2. Reload tmux with `tmux source-file ~/.config/tmux/tmux.conf`. Substitute `~/.tmux.conf` if needed.
3. Press your tmux prefix, then `A`. Expand a window to see individual pane labels.

If you already have a tree format, add `#{?#{!=:#{@agent_state},}, [#{@agent_state}],}` to its pane branch. Add `#{?@notify,[#{@notify}] ,}` to its window branch and `#{?@session_notify,[#{@session_notify}] ,}` to its session branch.

Reserve `@agent_state` for panes and `@agent_session_state` for sessions. The session label prioritizes working over unknown, then idle. A linked window contributes to every session that contains it.

## Completion notifications

When the watcher sees the same agent go directly from `working` to `idle` across consecutive polls, it sets:

- `@notify` on the window if no tmux client is viewing it.
- `@session_notify` on each session containing the window if no tmux client is attached to that session.

Both options are set to `1`.

When setting a marker, the watcher appends tmux acknowledgement hooks without replacing existing hooks. Selecting a window in an attached session clears `@notify`. Attaching to or switching into a session clears `@session_notify` and `@notify` on its current window. Selecting a window in a detached session does not clear either marker.

The hooks use `session-window-changed` and `client-session-changed`. They apply to the window or session named by the event. If an affected session already overrides one of these hooks, the watcher appends to that session’s hook too.

If you want the watcher to be the only source of completion markers, disable the Pi notification extension and Claude Code `Stop` notification hooks separately.

`--once` and the first poll after startup cannot emit completion markers. A turn that goes through `unknown` before `idle` or finishes between polls may not emit a marker. Unlike agent hooks, the watcher infers completion from terminal state.

## Enable OSC progress

The watcher prefers [OSC 9;4 progress sequences](https://conemu.github.io/en/AnsiEscapeCodes.html#ConEmu_specific_OSC) when the identified agent uses them to report active turns. tmux processes these sequences and exposes the result as [`pane_pb_state`](https://libtmux.org/en/tmux/latest/catalog/formats/pane_pb_state/). The watcher reads this state, not the escape sequences themselves.

- **Pi:** In `/settings`, turn on **Terminal progress**. See [`terminal.showTerminalProgress` in the Pi settings reference](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/settings.md). It defaults to off.
- **Claude Code:** In `/config`, check that **Terminal progress bar** is on. See [`terminalProgressBarEnabled` in the Claude Code settings reference](https://code.claude.com/docs/en/settings-reference#terminalprogressbarenabled). It defaults to on, but emission depends on terminal support.

To check whether progress reaches tmux, run this while an agent is working:

```sh
tmux list-panes -a -F '#{pane_id} #{pane_pb_state} #{@agent_state}'
```

The watcher treats `normal` and `indeterminate` as working. It treats `hidden` as idle after seeing active progress from the same agent process, as long as progress remains observable. If OSC progress is unavailable, the watcher falls back to the signals below.

## How detection works

- Each poll lists panes with `list-panes -a` and takes one process snapshot with `sysinfo`. The watcher looks for agents at the pane PID and among its descendants.
- Without a usable progress signal, a busy spinner in the terminal title means `working` for Claude Code or Codex. The `✳` title prefix means `idle` only for Claude Code.
- If neither signal classifies the agent, `capture-pane -p` reads the current application grid, not scrollback. The watcher does not log or save screen content.
  - Pi: a recognized working indicator near the prompt means `working`. A recognized editor frame and footer without that indicator means `idle`. The classifier also recognizes the default pi-vim bottom label, pi-lens widget, and Todos panel if present.
  - Claude Code: `esc to interrupt` in the footer below the live prompt means `working`. A stock shortcut or permission-mode hint without a working cue means `idle`.
  - Codex: A working or interrupt indicator near the prompt means `working`. The stock shortcut footer without a working cue means `idle`.
  - Antigravity: `esc to cancel` in the prompt footer means `working`; `? for shortcuts` means `idle`. The watcher ignores [Antigravity’s OSC progress bar](https://antigravity.google/docs/cli/statusline/#terminal-progress-bar-osc-94) because it does not distinguish an active turn from idle.
- Ambiguous captures and multiple agent branches in the same pane report `unknown`. Agents launched by an already identified agent do not count as separate branches.
- The watcher writes activity labels only when they change. It clears the pane label when the agent exits or the pane dies. It clears the session label when no agent remains. Stopping the watcher leaves the last labels in tmux until the next run.

`tmux_interface` 0.4 provides builders for list, capture, and pane-scoped set/unset. Its `-L` and `-S` support works with the same commands, so the watcher does not need a raw tmux fallback.

### Limits

- Process detection is local and heuristic. SSH, containers with separate PID namespaces, detached processes, and unfamiliar wrappers or process names may hide an agent. The watcher skips known noninteractive flags when it can read the command line. It does not check terminal focus, so a background or suspended agent can label its pane.
- Screen detection uses stock prompts and footers. Narrow panes, dialogs, customized status lines, and other UI versions may hide cues. If the busy indicator is hidden while the idle cues remain visible, screen capture cannot distinguish the states.
- Work that starts and finishes between polls may be missed. Process and pane snapshots are not atomic; transient states can persist until the next poll.

## Troubleshooting

If `choose-tree` shows no labels, check the pane and session options directly:

```sh
tmux list-panes -a -F '#{pane_id} #{pane_current_command} #{@agent_state}'
tmux list-sessions -F '#{session_name} #{@agent_session_state}'
```

If the watcher uses `-L` or `-S`, pass the same flag to `tmux`. A blank value means no state is set. `unknown` means the watcher detected the agent but could not classify its activity. If the option has a value but the tree shows no label, check the pane branch of `@tree-format`.

## Tests

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
bash tests/smoke-tmux.sh
```

The smoke test uses isolated tmux servers and simulated Pi, Claude Code, Codex, and Antigravity processes. It covers both socket selectors, the full default pulse cycle, a TOML override, state transitions, stale cleanup, capture filtering, and no writes when the label is unchanged. On tmux servers that expose OSC progress, it checks that progress overrides a conflicting Claude Code title. The test also checks completion markers for viewed and linked windows, session acknowledgement, and preservation of existing hooks.
