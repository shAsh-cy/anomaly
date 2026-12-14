#!/usr/bin/env bash
# P2, not run. AWDIT (isolation checking for register histories) would read
# the register projection (`anomaly convert --to register`, after a format
# adapter that does not exist yet). Building it means cloning a
# third-party repository, which the session that wrote this script was
# not permitted to do. Owner-run once a pinned source and format adapter
# are chosen.
set -euo pipefail
echo "install-awdit.sh: not implemented (P2); see docs/ORACLES.md" >&2
exit 2
