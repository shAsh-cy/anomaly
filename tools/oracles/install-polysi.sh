#!/usr/bin/env bash
# P1, not run. PolySI (SMT-based snapshot isolation checking for register
# histories) would read the register projection after a format adapter.
# Building it means cloning a third-party repository, which the session
# that wrote this script was not permitted to do. Owner-run.
set -euo pipefail
echo "install-polysi.sh: not implemented (P1); see docs/ORACLES.md" >&2
exit 2
