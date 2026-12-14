# Audit runbook

Commands for the owner to run hosted audits from WSL (Ubuntu). Agents do
not run any step that touches a hosted service, creates an account or
deploys (CONTRIBUTING R5). Read `docs/AUDIT_POLICY.md` first and record
the terms check there before the first hosted run.

Steps that depend on a vendor console or CLI whose interface may have
changed are marked "owner to verify".

## 0. Before any hosted run

```sh
cd ~/code/anomaly
source ~/.cargo/env
cargo build --release -p anomaly-cli
alias anomaly="$PWD/target/release/anomaly"

# .env holds every secret. It is git-ignored; the runner refuses to run if
# git tracks it.
cp .env.example .env
chmod 600 .env
git check-ignore .env            # must print ".env"
git ls-files --error-unmatch .env && echo "STOP: .env is tracked"
```

Edit `.env` with a text editor; never paste secrets on a command line
(shell history keeps them). The CLI reads `.env` itself and never prints
its values.

Budgets are enforced in code (`crates/anomaly-adapters/src/budgets.rs`)
and usage is kept per UTC day or month in `$XDG_STATE_HOME/anomaly/budget/<target>.json` (default `~/.local/state/anomaly/budget/`).
Every hosted run is limited to 5 transactions per second. Check the
ledger before and after each run:

```sh
cat "${XDG_STATE_HOME:-$HOME/.local/state}"/anomaly/budget/{neon,libsql,d1,do}.json 2>/dev/null
```

| Target | Budget | Period |
| --- | --- | --- |
| `neon` | 5000 milli-CU-hours, 200 MB egress | month |
| `turso-cloud` | 100,000 rows written | month |
| `d1` | 10,000 rows written, 10,000 requests | day |
| `do` | 10,000 rows written, 10,000 requests | day |

Rows are charged at two per written row (index updates), compute at 2 CU
for the run's wall time plus 5 minutes of idle tail, and egress at the
JSON size of each result plus 512 bytes. These are deliberate
overestimates.

## 1. Local rehearsal (no network)

Run the same workloads locally first; this exercises every code path a
hosted run uses except TLS and the vendor endpoints.

```sh
. tools/oracles/env.sh           # sets ANOMALY_PG_BIN
anomaly init --target postgres   # creates .local-data/pg/main on port 54329
anomaly run --target postgres --workload d --level rr --duration 30s
anomaly run --target postgres --workload d --level ser --duration 60s \
  --faults terminate,reset,delay,restart,retry,hop
anomaly init --target sqlite && anomaly run --target sqlite --workload d --duration 30s
anomaly init --target turso-child && \
  anomaly run --target turso-child --workload d --duration 30s --faults kill
anomaly init --target turso-mvcc && \
  anomaly run --target turso-mvcc --workload d --level si --duration 30s
```

Each run writes `runs/<timestamp>-<target>/` with `history.jsonl`,
`run.json` (target, workload, seed, level, faults, budget usage) and
`report.json`. The last 20 runs and at most 2 GB are kept.

## 2. Neon

Create a throwaway project (owner to verify current console labels):

1. Sign in at the Neon console and create a project named
   `anomaly-audit` in a region near you, PostgreSQL 17 or later.
2. Compute settings: autoscaling maximum 2 CU or less (the budget assumes
   2 CU), scale to zero after 5 minutes.
3. Add a read replica compute to the default branch.
4. Create a role `anomaly` with a generated password and a database
   `anomaly` owned by it. Do not use the project owner role.
5. From "Connect", copy three connection strings for that role and
   database: direct, pooled (host contains `-pooler`) and the read
   replica. Each must end with `?sslmode=require`; add it if missing.

Put them in `.env`:

```
NEON_DIRECT_URL=postgres://anomaly:...@ep-...neon.tech/anomaly?sslmode=require
NEON_POOLED_URL=postgres://anomaly:...@ep-...-pooler...neon.tech/anomaly?sslmode=require
NEON_REPLICA_URL=postgres://anomaly:...@ep-...neon.tech/anomaly?sslmode=require
```

The adapter refuses any non-local PostgreSQL URL without
`sslmode=require` and verifies the server certificate against the
webpki roots.

```sh
anomaly init --target neon
anomaly run --target neon --workload d --level ser --duration 10m --processes 4
anomaly run --target neon --workload d --level rr --duration 10m --processes 4
```

A 10 minute run is charged about 500 milli-CU-hours (2 CU for 15
minutes), so the monthly budget allows about ten such runs.

## 3. Turso Cloud

Install the Turso CLI and create a database (owner to verify):

```sh
curl -sSfL https://get.tur.so/install.sh | bash
~/.turso/turso auth login
~/.turso/turso db create anomaly-audit
~/.turso/turso db show anomaly-audit --url
~/.turso/turso db tokens create anomaly-audit --expiration 7d
```

Put the URL and token in `.env`:

```
TURSO_URL=libsql://anomaly-audit-<org>.turso.io
TURSO_TOKEN=<token>
```

```sh
anomaly init --target turso-cloud
anomaly run --target turso-cloud --workload d --duration 10m --processes 4
```

The adapter speaks Hrana over HTTPS (`/v2/pipeline`), one stream per
transaction. At 5 transactions per second and about 2.5 billed rows per
transaction, a 10 minute run is charged about 7,500 rows.

## 4. Cloudflare D1 and Durable Objects

The Worker lives in `targets/cloudflare/`. The owner deploys it; agents
never run `wrangler login` or `wrangler deploy`. Commands below are owner
to verify against the Worker's own README once it lands.

```sh
cd targets/cloudflare
npm ci
npx wrangler login
npx wrangler d1 create anomaly-audit          # copy the database id into wrangler config
openssl rand -hex 32                           # the Worker secret; keep it for .env
npx wrangler secret put WORKER_SECRET          # paste the value
npx wrangler deploy
cd ../..
```

The Worker creates tables lazily (`CREATE TABLE IF NOT EXISTS`) and
allows `anomaly_t0` to `anomaly_t3`, their `_ix` variants and
`anomaly_sentinel` (see `targets/cloudflare/wrangler.toml`). The client
never sends SQL, so `anomaly init --target d1` is a no-op, the sentinel
check reads row 0 of `anomaly_sentinel` through the contract, and
teardown is unsupported: tables stay until the D1 database or the
Durable Object is deleted from the dashboard (owner to verify).

```
WORKER_URL=https://anomaly-target.<account>.workers.dev
WORKER_SECRET=<the hex value>
```

```sh
anomaly init --target d1
anomaly run --target d1 --workload d --duration 10m --processes 2
anomaly run --target do --workload d --duration 10m --processes 2
```

A 10 minute run at 5 transactions per second is 3,000 requests and about
7,500 billed rows, within one day's budget for each backend.

## 5. Check results

```sh
RUN=$(ls -d runs/*-neon* | tail -1)
anomaly check "$RUN/history.jsonl" --model serializable --model snapshot-isolation
anomaly check "$RUN/history.jsonl" --json > "$RUN/report.json"
anomaly explain "$RUN/report.json" 0
```

Exit codes: 0 consistent with the requested models, 1 anomalies, 2
unknown or search budget exhausted, 3 error. Hosted runs also copy the
history and report to `findings/private/<run>/`.

Before treating anything as a finding, read the vendor's documented
guarantees (`docs/targets/<name>.md` when written). A stale read from an
asynchronous replica, for example, is documented behaviour.

## 6. Private report

Write the report only under `findings/private/` (git-ignored):

```sh
mkdir -p findings/private
cp "$RUN/run.json" "findings/private/$(basename "$RUN")/"
$EDITOR "findings/private/$(date -u +%Y-%m-%d)-report.md"
git status --ignored --short findings/   # must show only "!!" entries
```

Include: target and endpoint kinds, isolation level requested, the exact
`anomaly run` command and seed, `run.json`, the history, the report, the
anomaly explanation, and the vendor documentation the behaviour
contradicts. Follow the disclosure steps in `docs/AUDIT_POLICY.md`.
Nothing vendor-specific goes into commits, docs or the UI.

## 7. Clean up

Hosted runs drop their workload tables at the end. Then remove the
throwaway resources (owner to verify):

```sh
# Neon: delete the anomaly-audit project in the console.
~/.turso/turso db tokens invalidate anomaly-audit
~/.turso/turso db destroy anomaly-audit
cd targets/cloudflare && npx wrangler delete && npx wrangler d1 delete anomaly-audit && cd ../..
```

Finally remove the hosted values from `.env` (keep `ANOMALY_PG_BIN`) and
confirm nothing secret is staged: `git status --short` and
`gitleaks protect --staged`.
