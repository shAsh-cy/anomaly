# Sourced by scripts that start long-running processes. Every process
# started with `procs_spawn` is registered in a run file under
# .local-data/run/ and stopped when the script exits, also on failure or
# on a signal (trap). `scripts/procs-check.sh` lists anything a run file
# still names that is alive.
#
#   . scripts/lib/procs.sh
#   procs_init my-script          # once, sets the trap
#   procs_spawn some-server --port 1234 > log 2>&1
#   pid=$PROCS_LAST
#
# A script that sets its own EXIT trap must call `procs_cleanup` from it.

PROCS_ROOT="$(git -C "$(dirname "${BASH_SOURCE[0]}")" rev-parse --show-toplevel)"
PROCS_DIR="$PROCS_ROOT/.local-data/run"
PROCS_FILE=""
PROCS_LAST=""

procs_init() {
  mkdir -p "$PROCS_DIR"
  PROCS_FILE="$PROCS_DIR/${1:-script}.$$.pids"
  : > "$PROCS_FILE"
  trap procs_cleanup EXIT
  trap 'procs_cleanup; exit 130' INT
  trap 'procs_cleanup; exit 143' TERM
}

# Register a PID started some other way.
procs_register() {
  [[ -n "$PROCS_FILE" ]] || { echo "procs: procs_init was not called" >&2; return 1; }
  echo "$1" >> "$PROCS_FILE"
}

# Start a command in the background and register its PID in PROCS_LAST.
# Redirections apply to the command.
procs_spawn() {
  "$@" &
  PROCS_LAST=$!
  procs_register "$PROCS_LAST"
}

# A PID and all its descendants, parents first.
procs_tree() {
  local pid=$1 child
  echo "$pid"
  for child in $(pgrep -P "$pid" 2>/dev/null); do procs_tree "$child"; done
}

# Stop one PID and its descendants (a background function or subshell
# runs its command as a child): TERM, wait up to 10 s, then KILL.
procs_stop() {
  local pids p alive
  pids=$(procs_tree "$1")
  # shellcheck disable=SC2086
  kill $pids 2>/dev/null || true
  for _ in $(seq 1 50); do
    alive=0
    for p in $pids; do kill -0 "$p" 2>/dev/null && alive=1; done
    [[ $alive == 0 ]] && return 0
    sleep 0.2
  done
  # shellcheck disable=SC2086
  kill -9 $pids 2>/dev/null || true
}

procs_cleanup() {
  local rc=$?
  if [[ -n "$PROCS_FILE" && -f "$PROCS_FILE" ]]; then
    local pid
    while read -r pid; do
      [[ -n "$pid" ]] && procs_stop "$pid"
    done < "$PROCS_FILE"
    rm -f "$PROCS_FILE"
  fi
  return "$rc"
}
