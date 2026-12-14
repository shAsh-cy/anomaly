#!/usr/bin/env bash
# P2, not run. Plume (weak-isolation checking for register histories)
# would read the register projection after a format adapter. Building it
# means cloning a third-party repository, which the session that wrote
# this script was not permitted to do. Owner-run.
set -euo pipefail
echo "install-plume.sh: not implemented (P2); see docs/ORACLES.md" >&2
exit 2
