# Security policy

## Reporting a vulnerability in Anomaly

Use GitHub private vulnerability reporting on this repository (Security tab, Report a vulnerability).
Include a description and, if possible, a history file that reproduces
the problem. Do not open a public issue for security problems. You will
get an acknowledgement within 7 days.

Anomaly parses untrusted history files in the CLI and in the browser. A
crash, hang or unbounded memory use on any input is a security bug.

## Findings about databases

Anomaly is used to measure isolation behaviour of databases. Findings about
a named vendor's hosted service follow `docs/AUDIT_POLICY.md`: private
report to the vendor first, publication after a fix or 90 days.

The threat model is in `docs/THREAT_MODEL.md`.
