# 0005 Nothing is deployed, published, pushed or disclosed by the build

Status: accepted (planning decision)

## Decision

The build runs against local targets only: no `git push`, no deploy, no `wrangler login` or `wrangler deploy`, no account creation, no network calls to hosted databases. Hosted audits are owner-run afterwards from `docs/RUNBOOK_AUDIT.md`.

## Consequences

Every crate sets `publish = false`. Hosted adapters are tested against local equivalents and their hosted paths are listed in `docs/STATUS.md` under "Unexercised paths".
