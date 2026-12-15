#!/usr/bin/env bash
# Test: a script that registers background processes with
# scripts/lib/procs.sh stops them, and their children, when it exits
# normally, when it fails and when it is sent SIGTERM.
set -euo pipefail
root="$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL procs-cleanup: $*" >&2; exit 1; }

cat > "$tmp/child.sh" <<CHILD
#!/usr/bin/env bash
set -euo pipefail
. "$root/scripts/lib/procs.sh"
procs_init procs-test
# A background function whose command is a grandchild of this script.
nested() { sleep 300; }
procs_spawn nested
echo "\$PROCS_LAST" > "$tmp/pid.\$1"
pgrep -P "\$PROCS_LAST" > "$tmp/grandchild.\$1" || true
case "\$1" in
  ok) exit 0 ;;
  fail) false ;;
  term) procs_spawn sleep 300; wait \$PROCS_LAST ;;
esac
CHILD
chmod +x "$tmp/child.sh"

gone() { ! kill -0 "$1" 2>/dev/null; }
check() {
  local mode=$1 p g
  for _ in $(seq 1 50); do [[ -s "$tmp/pid.$mode" ]] && break; sleep 0.1; done
  p=$(cat "$tmp/pid.$mode")
  for _ in $(seq 1 100); do gone "$p" && break; sleep 0.1; done
  gone "$p" || fail "$mode: background pid $p still running"
  for g in $(cat "$tmp/grandchild.$mode" 2>/dev/null); do
    for _ in $(seq 1 100); do gone "$g" && break; sleep 0.1; done
    gone "$g" || fail "$mode: grandchild $g still running"
  done
  ls "$root"/.local-data/run/procs-test.*.pids >/dev/null 2>&1 && fail "$mode: run file left behind"
  return 0
}

"$tmp/child.sh" ok; check ok
set +e; "$tmp/child.sh" fail; rc=$?; set -e
[[ $rc != 0 ]] || fail "failing script exited 0"
check fail
"$tmp/child.sh" term & s=$!
for _ in $(seq 1 50); do [[ -s "$tmp/grandchild.term" ]] && break; sleep 0.1; done
kill -TERM "$s"; wait "$s" || true
check term
echo "ok procs-cleanup"
