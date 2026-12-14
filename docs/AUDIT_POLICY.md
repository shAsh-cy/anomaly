# Audit policy

This page records the terms reading that hosted audits rest on and the
disclosure process. It is an interpretation, not legal advice. The
owner re-reads each clause before any hosted run.

## Terms

| Vendor | Reading | Source check (2026-12-14) |
| --- | --- | --- |
| Cloudflare (D1, Durable Objects) | The Self-Serve Subscription Agreement, section 2.2.2, permits benchmark tests and requires that published results include the information needed to reproduce them. | Read at https://www.cloudflare.com/terms/ |
| Neon | No benchmarking or competitive-analysis clause was found in the pages fetched (Product Specific Schedule, last updated October 14, 2026). The governing master agreement was not checked. | owner to verify |
| Turso | Planning notes say the terms of use (March 2024) forbid unreasonable load and limit use to internal or personal purposes. During the check, https://turso.tech/terms-of-use redirected to another vendor's terms page, so the current Turso terms were not read. | owner to verify before any Turso Cloud run |
| Supabase | Terms of Service section 2(c)(vi) forbid using Supabase IP "for purposes of competitive analysis". Excluded (ADR 0004). | Read at https://supabase.com/terms |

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
