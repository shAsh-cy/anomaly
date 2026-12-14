# Audit policy

This page records the terms reading that hosted audits rest on and the
disclosure process. It is an interpretation, not legal advice. The terms
summaries below come from the project's planning notes (December 2026);
the owner verifies each against the current text before any hosted run and
records the retrieval date here.

## Terms

| Vendor | Reading | Verified by owner |
| --- | --- | --- |
| Cloudflare (D1, Durable Objects) | The self-serve subscription agreement permits benchmarking and requires that published results include the information needed to replicate them. | owner to verify |
| Neon | The terms of service (October 2026) contain no benchmarking clause. | owner to verify |
| Turso | The terms of use (March 2024) forbid unreasonable load and limit use to internal or personal purposes. Audits stay within budget and results are disclosed privately first. | owner to verify |
| Supabase | The terms forbid use for competitive analysis. Excluded (ADR 0004). | not applicable |

## Load

Every hosted target has a budget enforced in code by `anomaly-adapters`,
set at about 10% of the free allowance, and every hosted run is limited to
5 transactions per second. The runner refuses to start when the day's or
month's budget is spent, when `.env` is tracked by git, or when the
sentinel table created by `anomaly init` is missing. Hosted runs drop their
tables at the end and count the cleanup against the budget.

## Disclosure

1. Findings against a named vendor are written only to `findings/private/`
   (git-ignored).
2. The owner reports privately to the vendor first, with the history file,
   the report and the command that reproduces it.
3. Publication happens after a fix or after 90 days, whichever comes first.
4. Nothing vendor-specific is committed before publication: not in the
   README, docs, UI, commit messages or the paper draft.

Behaviour that a vendor documents (for example stale reads from an
asynchronous replica) is documented behaviour, not a finding. Each
`docs/targets/<name>.md` states what would count as a finding.

Local open-source engines (PostgreSQL, SQLite, Turso's open-source engine)
may be documented in the repository. Upstream issues are filed by the
owner.
