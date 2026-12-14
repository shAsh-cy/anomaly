#!/usr/bin/env bash
# Run a command with the extra shared libraries Playwright's Chromium needs
# on hosts without them (no root): LD_LIBRARY_PATH is set for that command
# only. Library folders, first match wins:
#   $ANOMALY_PW_LIBS, ~/.local/playwright-libs, ~/.cache/ms-playwright/syslibs/root
# Usage: web/scripts/pw-env.sh npx playwright test
set -euo pipefail
libs=""
for base in "${ANOMALY_PW_LIBS:-}" "$HOME/.local/playwright-libs" "$HOME/.cache/ms-playwright/syslibs/root"; do
  [ -n "$base" ] && [ -d "$base" ] || continue
  for sub in "" /lib /usr/lib /lib/x86_64-linux-gnu /usr/lib/x86_64-linux-gnu; do
    if [ -d "$base$sub" ] && compgen -G "$base$sub/*.so*" >/dev/null; then
      libs="${libs:+$libs:}$base$sub"
    fi
  done
  [ -n "$libs" ] && break
done
if [ -n "$libs" ]; then
  export LD_LIBRARY_PATH="$libs${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
exec "$@"
