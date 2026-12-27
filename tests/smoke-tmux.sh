#!/usr/bin/env bash
# Run from the repository root after cargo build.
set -euo pipefail

work=$(mktemp -d)
socket="$work/test socket"
name="tmux-agent-state-test-$$"
WATCH_TEST_TMUX=$(command -v tmux)
export WATCH_TEST_TMUX WATCH_TEST_LOG="$work/commands"
export XDG_CONFIG_HOME="$work/config"
watcher=target/debug/tmux-agent-state
cleanup() {
    if [[ -n ${watcher_pid:-} ]]; then
        kill "$watcher_pid" 2>/dev/null || true
        wait "$watcher_pid" 2>/dev/null || true
    fi
    tmux -S "$socket" kill-server 2>/dev/null || true
    if [[ -n ${client_pid:-} ]]; then
        wait "$client_pid" 2>/dev/null || true
    fi
    tmux -L "$name" kill-server 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

mkdir "$work/bin"
# Use the running Bash path, including on hosts without /usr/bin/env.
printf '#!%s\n' "$BASH" > "$work/bin/tmux"
cat >> "$work/bin/tmux" <<'EOF'
printf '%s\n' "$*" >> "$WATCH_TEST_LOG"
exec "$WATCH_TEST_TMUX" "$@"
EOF
chmod +x "$work/bin/tmux"

# These processes emulate agent names and displayed UIs without a model.
cat > "$work/pi" <<'EOF'
printf '%s\n' '── ⠋ Working ───────────────────────────' '' \
    '────────────────────────────────────────' '~/project (main)' '0.0%/200k (auto)     test-model'
touch "$FIXTURE/working"
while [[ ! -e "$FIXTURE/idle" ]]; do sleep 0.05; done
printf '\033[2J\033[H'
printf '%s\n' '────────────────────────────────────────' '' \
    '────────────────────────────────────────' '~/project (main)' '0.0%/200k (auto)     test-model'
touch "$FIXTURE/idle-ready"
while [[ ! -e "$FIXTURE/unknown" ]]; do sleep 0.05; done
printf '\033[2J\033[H%s\n' 'Choose a session:'
while [[ ! -e "$FIXTURE/exit" ]]; do sleep 0.05; done
EOF
cat > "$work/claude" <<'EOF'
rule='────────────────────────────────────────'
printf '%s\n' "$rule" '❯ ' "$rule" '  ⏸ manual mode on · ? for shortcuts'
touch "$FIXTURE/claude-idle"
while [[ ! -e "$FIXTURE/idle" ]]; do sleep 0.05; done
printf '\033[2J\033[H'
printf '%s\n' '✽ Metamorphosing…' "$rule" '❯ ' "$rule" '  ⏸ manual mode on · esc to interrupt'
touch "$FIXTURE/claude-working"
while [[ ! -e "$FIXTURE/claude-finish" ]]; do sleep 0.05; done
printf '\033[2J\033[H'
printf '%s\n' "$rule" '❯ ' "$rule" '  ⏸ manual mode on · ? for shortcuts'
while [[ ! -e "$FIXTURE/claude-unknown" ]]; do sleep 0.05; done
printf '\033[2J\033[H%s\n' 'Do you want to proceed?'
while [[ ! -e "$FIXTURE/exit" ]]; do sleep 0.05; done
EOF
cat > "$work/host" <<'EOF'
bash -c 'exec -a "$1" bash "$FIXTURE/$1"' agent "$1"
touch "$FIXTURE/$1-exited"
sleep 30
EOF

server() { tmux -S "$socket" "$@"; }
poll() { PATH="$work/bin:$PATH" "$watcher" --once -S "$socket"; }
state() { server display-message -p -t "$1" '#{@agent_state}'; }
wait_for() {
    for _ in {1..100}; do
        [[ ! -e "$work/$1" ]] || return 0
        sleep 0.05
    done
    printf 'Timed out waiting for %s\n' "$1" >&2
    return 1
}

server -f /dev/null new-session -d -s source -x 80 -y 20 -e "FIXTURE=$work" 'bash "$FIXTURE/host" pi'
server new-window -d 'sleep 30'
server new-window -d 'bash "$FIXTURE/host" claude'
server set-option -p -t %1 @agent_state idle
server set-option -w -t %0 @notify 1
wait_for working
wait_for claude-idle
server set-option -p -t %2 @agent_state ○
poll
[[ $(state %0) == ⁘ && -z $(state %1) && -z $(state %2) ]]
[[ $(server show-options -qv -t source @agent_session_state) == ⁘ ]]
[[ $(server display-message -p -t %0 '#{@notify}') == 1 ]]
if grep -q 'capture-pane.*%1' "$WATCH_TEST_LOG"; then
    printf 'Captured a pane without an agent\n' >&2
    exit 1
fi

: > "$WATCH_TEST_LOG"
poll
[[ $(< "$WATCH_TEST_LOG") != *set-option* ]]

config="$XDG_CONFIG_HOME/tmux-agent-state/config.toml"
mkdir -p "${config%/*}"
server new-session -d -s idle-only 'sleep 30'
server link-window -ds source:2 -t idle-only:4
printf '%s\n' 'use_idle_icon = true' 'idle_icon = "●"' 'spinner_frames = ["a", "b"]' 'poll_interval_ms = 80' > "$config"
poll
[[ $(state %0) == a && $(state %2) == ● ]]
[[ $(server show-options -qv -t idle-only @agent_session_state) == ● ]]
printf '%s\n' 'use_idle_icon = false' > "$config"
poll
[[ -z $(state %2) && -z $(server show-options -qv -t idle-only @agent_session_state) ]]
server kill-session -t idle-only

# A slow detection poll must not slow down the animation.
printf '%s\n' 'spinner_frames = ["a", "b", "c", "d"]' 'poll_interval_ms = 5000' > "$config"
: > "$WATCH_TEST_LOG"
PATH="$work/bin:$PATH" "$watcher" -S "$socket" &
watcher_pid=$!
for _ in {1..30}; do
    [[ $(state %0) != a ]] || break
    sleep 0.05
done
[[ $(state %0) == a ]]
sleep 1
kill "$watcher_pid"
wait "$watcher_pid" || true
unset watcher_pid
[[ $(grep -c 'list-panes' "$WATCH_TEST_LOG") == 1 ]]
updates=$(grep -c 'set-option.*@agent_session_state' "$WATCH_TEST_LOG")
[[ $updates -ge 3 && $updates -le 6 ]]

printf '%s\n' 'spinner_frames = ["a", "b"]' 'poll_interval_ms = 80' > "$config"

: > "$WATCH_TEST_LOG"
PATH="$work/bin:$PATH" "$watcher" -S "$socket" &
watcher_pid=$!
for _ in {1..30}; do
    [[ $(grep -c 'list-panes' "$WATCH_TEST_LOG") -lt 5 ]] || break
    sleep 0.1
done
[[ $(grep -c 'list-panes' "$WATCH_TEST_LOG") -ge 5 ]]
kill "$watcher_pid"
wait "$watcher_pid" || true
unset watcher_pid
rm "$config"

working_pattern='@(⁘|⁙|·)'
wait_for_state() {
    local pattern=$2 format=${3:-'#{@agent_state}'}
    for _ in {1..50}; do
        # Match either a literal label or the working-frame pattern.
        # shellcheck disable=SC2053
        [[ $(server display-message -p -t "$1" "$format") != $pattern ]] || return 0
        sleep 0.1
    done
    printf 'Timed out waiting for state %s in %s\n' "$2" "$1" >&2
    server display-message -p -t "$1" '#{pane_title}:#{pane_pb_state}:#{@agent_state}:#{pane_pid}' >&2
    server capture-pane -pt "$1" >&2
    return 1
}

wait_for_session_state() { wait_for_state "$1:" "$2" '#{@agent_session_state}'; }

server new-session -d -s visible 'sleep 30'
server new-session -d -s linked 'sleep 30'
server link-window -ds source:0 -t visible:4
server link-window -ds source:0 -t linked:4
server link-window -ds source:2 -t visible:5
server set-hook -g session-window-changed 'set-option -g @window_hook_seen 1'
server set-hook -g client-session-changed 'set-option -g @session_hook_seen 1'
server set-hook -t linked client-session-changed 'set-option @local_session_hook_seen 1'
mkfifo "$work/control"
exec 3<> "$work/control"
TMUX='' TMUX_PANE='' server -C attach-session -t visible <&3 > "$work/client-log" &
client_pid=$!
for _ in {1..20}; do
    [[ $(server list-clients -F '#{session_name}') != visible ]] || break
    sleep 0.1
done
[[ $(server list-clients -F '#{session_name}') == visible ]]

server set-option -wu -t %0 @notify
server set-option -p -t %0 @agent_state unknown
# A stale working marker must not count as an observed turn on startup.
server set-option -p -t %2 @agent_state ⁘
"$watcher" -S "$socket" &
watcher_pid=$!
wait_for_state %0 ⁘
wait_for_state %2 ''
wait_for_session_state linked "$working_pattern"
[[ -z $(server display-message -p -t %2 '#{@notify}#{@session_notify}') ]]
for frame in ⁙ · ⁙ ⁘; do
    wait_for_session_state source "$frame"
done

touch "$work/idle"
wait_for idle-ready
wait_for claude-working
wait_for_state %0 ''
wait_for_state %2 "$working_pattern"
for _ in {1..20}; do
    [[ $(server display-message -p -t source:0 '#{@notify}:#{@session_notify}') != 1:1 ]] || break
    sleep 0.1
done
[[ $(server display-message -p -t source:0 '#{@notify}:#{@session_notify}') == 1:1 ]]
[[ $(server display-message -p -t linked:4 '#{@session_notify}') == 1 ]]
[[ -z $(server display-message -p -t visible:4 '#{@session_notify}') ]]
# Selecting a window in a detached session does not acknowledge the marker.
server select-window -t linked:4
[[ $(server display-message -p -t linked:4 '#{@notify}:#{@session_notify}') == 1:1 ]]
server set-option -gu @window_hook_seen
server select-window -t visible:4
wait_for_state visible:4 '' '#{@notify}'
[[ $(server show-options -gqv @window_hook_seen) == 1 ]]
[[ $(server display-message -p -t linked:4 '#{@session_notify}') == 1 ]]

# Entering a session acknowledges its marker and the currently viewed window.
server set-option -w -t linked:4 @notify 1
server switch-client -t linked
wait_for_state linked:4 '' '#{@notify}#{@session_notify}'
[[ $(server show-options -qv -t linked @local_session_hook_seen) == 1 ]]
[[ $(server display-message -p -t source:0 '#{@session_notify}') == 1 ]]
server set-option -gu @session_hook_seen
server switch-client -t source
wait_for_state source:0 '' '#{@session_notify}'
[[ $(server show-options -gqv @session_hook_seen) == 1 ]]
server switch-client -t visible

server select-window -t visible:5
touch "$work/claude-finish"
wait_for_state %2 ''
wait_for_session_state source ''
wait_for_session_state linked ''
for _ in {1..20}; do
    [[ $(server display-message -p -t source:2 '#{@session_notify}') != 1 ]] || break
    sleep 0.1
done
[[ $(server display-message -p -t source:2 '#{@session_notify}') == 1 ]]
[[ -z $(server display-message -p -t visible:5 '#{@notify}#{@session_notify}') ]]
server set-option -u -t source: @session_notify

touch "$work/unknown"
wait_for_state %0 unknown
wait_for_session_state source unknown
[[ -z $(state %2) ]]
touch "$work/claude-unknown"
wait_for_state %2 unknown
touch "$work/exit"
wait_for pi-exited
wait_for claude-exited
wait_for_state %0 ''
wait_for_state %2 ''
wait_for_session_state source ''
wait_for_session_state linked ''
wait_for_session_state visible ''
[[ -z $(server display-message -p -t source:0 '#{@notify}#{@session_notify}') ]]
[[ -z $(server display-message -p -t %2 '#{@notify}') ]]

tmux -L "$name" -f /dev/null new-session -d 'sleep 30'
tmux -L "$name" set-option -p -t %0 @agent_state unknown
tmux -L "$name" set-option @agent_session_state unknown
"$watcher" --once -L "$name"
[[ -z $(tmux -L "$name" display-message -p -t %0 '#{@agent_state}#{@agent_session_state}') ]]
# Exercise OSC precedence where available.
cat > "$work/claude" <<'EOF'
printf '\033]2;✳ Claude\007'
while [[ ! -e "$FIXTURE/osc-start" ]]; do sleep 0.05; done
if [[ -e "$FIXTURE/osc-supported" ]]; then
    printf '\033]9;4;3\007'
else
    printf '\033]2;◓ Claude\007'
fi
while [[ ! -e "$FIXTURE/osc-clear" ]]; do sleep 0.05; done
if [[ -e "$FIXTURE/osc-supported" ]]; then
    printf '\033]2;◓ Claude\007\033]9;4;0\007'
else
    printf '\033]2;✳ Claude\007'
fi
while [[ ! -e "$FIXTURE/osc-exit" ]]; do sleep 0.05; done
EOF
osc_pane=$(server new-window -d -t source: -P -F '#{pane_id}' 'bash "$FIXTURE/host" claude')
wait_for_state "$osc_pane" ''
if [[ $(server display-message -p -t "$osc_pane" '#{pane_pb_state}') == hidden ]]; then
    touch "$work/osc-supported"
fi
touch "$work/osc-start"
wait_for_state "$osc_pane" "$working_pattern"
touch "$work/osc-clear"
wait_for_state "$osc_pane" ''
for _ in {1..20}; do
    [[ $(server display-message -p -t "$osc_pane" '#{@notify}:#{@session_notify}') != 1:1 ]] || break
    sleep 0.1
done
[[ $(server display-message -p -t "$osc_pane" '#{@notify}:#{@session_notify}') == 1:1 ]]
touch "$work/osc-exit"
wait_for_state "$osc_pane" ''
# Multiple completions do not append duplicate acknowledgement hooks.
[[ $(server show-hooks -g | grep -c '^session-window-changed.*set-option -qwu @notify') == 1 ]]
[[ $(server show-hooks -g | grep -c '^client-session-changed.*set-option -qu @session_notify') == 1 ]]

for agent in codex agy; do
    cat > "$work/$agent" <<'EOF'
rule='────────────────────────────────────────'
if [[ ${0##*/} == codex ]]; then prompt='›'; else prompt='>'; fi
render() {
    printf '\033[2J\033[H'
    if [[ $1 == working && $prompt == '›' ]]; then
        printf '%s\n' '• Working (1s • esc to interrupt)'
    fi
    printf '%s\n' "$rule" "$prompt " "$rule"
    if [[ $1 == working && $prompt == '>' ]]; then
        printf '%s\n' '-- INSERT -- esc to cancel           auto · Gemini Neon · high'
    else
        printf '%s\n' '? for shortcuts'
    fi
}
render idle
while [[ ! -e "$FIXTURE/new-agents-start" ]]; do sleep 0.05; done
render working
while [[ ! -e "$FIXTURE/new-agents-finish" ]]; do sleep 0.05; done
render idle
while [[ ! -e "$FIXTURE/new-agents-exit" ]]; do sleep 0.05; done
EOF
done
codex_pane=$(server new-window -d -t source: -P -F '#{pane_id}' 'bash "$FIXTURE/host" codex')
agy_pane=$(server new-window -d -t source: -P -F '#{pane_id}' 'bash "$FIXTURE/host" agy')
touch "$work/new-agents-start"
wait_for_state "$codex_pane" "$working_pattern"
wait_for_state "$agy_pane" "$working_pattern"
touch "$work/new-agents-finish"
wait_for_state "$codex_pane" ''
wait_for_state "$agy_pane" ''
touch "$work/new-agents-exit"
wait_for_state "$codex_pane" ''
wait_for_state "$agy_pane" ''
printf 'Isolated tmux smoke test passed\n'
