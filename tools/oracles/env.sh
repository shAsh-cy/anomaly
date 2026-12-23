# Sourced by scripts that need the user-local toolchain. Does not modify the
# owner's shell profile.
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
for d in "$HOME"/.local/opt/jdk-21*; do
  if [ -x "$d/bin/java" ]; then export JAVA_HOME="$d"; export PATH="$d/bin:$PATH"; fi
done
if [ -z "${ANOMALY_PG_BIN:-}" ]; then
  for d in "$HOME"/.local/opt/postgres/bin "$HOME"/.local/pgsql*/bin "$HOME"/pg*/bin; do
    if [ -x "$d/postgres" ]; then export ANOMALY_PG_BIN="$d"; break; fi
  done
fi
# elle-cli built by tools/oracles/install-elle.sh.
if [ -z "${ANOMALY_ELLE_JAR:-}" ] && [ -f "$HOME/.local/opt/elle-cli/elle-cli.jar" ]; then
  export ANOMALY_ELLE_JAR="$HOME/.local/opt/elle-cli/elle-cli.jar"
fi
