# Web data files

The explorer reads generated JSON files from `data/` next to `index.html`
(in the source tree: `web/public/data/`). Every file is optional: a
missing file shows "not run" or an empty state, and a file that fails
validation shows an error naming the JSON path that failed. The shapes are
defined, with runtime validators, in `web/src/data/schemas.ts`; that file
is the reference and this page summarises it.

Rules for generators:

- Write files only from a committed command, and put that command in
  `generated_by`. The UI prints it under every figure.
- Never hand-edit numbers. The UI shows exactly what the file says and
  computes no rates or totals of its own.
- Hosted targets are always rendered as "not run" in the matrix,
  whatever the file says (CONTRIBUTING rule R7).
- Report and history types come from `crates/anomaly-history`
  (`web/src/gen/types.ts`); a scenario's `report` must be the checker's
  output for its `history`, byte for byte as `anomaly check` writes it.

Development fixtures live in `web/src/fixtures/data/` with the same layout.
They are clearly fake (`generated_by` says so) and are served only by the
dev and preview servers when `ANOMALY_FIXTURE_DATA=1` is set; the
production build never contains them.

## Common fields

Every file is a JSON object with:

| Field | Type | Meaning |
| --- | --- | --- |
| `v` | `1` | Format version. |
| `generated_by` | string | The committed command that wrote the file. |
| `generated_at` | string | ISO 8601 time of the run. |

## `scenarios/index.json`

```json
{
  "v": 1, "generated_by": "...", "generated_at": "...",
  "scenarios": [
    { "id": "lost-update", "title": "Lost update", "summary": "One line.", "file": "lost-update.json" }
  ]
}
```

`id` is a lowercase slug (`[a-z0-9][a-z0-9-]{0,63}`); `file` is a file
name in `scenarios/` matching `[a-z0-9][a-z0-9-]{0,63}\.json`. The first
entry is the default scenario shown on load. Curate 6 to 8.

## `scenarios/<id>.json`

```json
{
  "v": 1, "generated_by": "...", "generated_at": "...",
  "id": "lost-update",
  "title": "Lost update",
  "description": "Two or three sentences shown under the title.",
  "history": "<the history as JSONL text: header line, then one Op per line>",
  "report": { "...": "anomaly_history::Report" },
  "anomaly": 0
}
```

`anomaly` is the id of the anomaly to feature, or `null` for the first.
The main thread reads only the header and the operations the featured
anomaly refers to (`TxnRef.invoke`, `TxnRef.complete` and
`Justification.ops`). The timeline worker reads every operation's
`index`, `process`, `session`, `type` and `time` for the whole-history
overview strip (ADR 0030), so the history can be the full run. Keep
curated histories small (under about 200 KB): the scenario file is
fetched and validated on the main thread before the first render.

## `matrix.json`

```json
{
  "v": 1, "generated_by": "...", "generated_at": "...",
  "targets": [{ "id": "pg-rr", "label": "PostgreSQL repeatable read", "hosted": false }],
  "classes": ["G0", "G-single", "G2"],
  "faults": [{ "id": "none", "label": "no faults" }],
  "cells": [{ "target": "pg-rr", "class": "G2", "fault": "none", "status": "detected", "runs": 5 }]
}
```

`status` is one of `detected`, `not-detected`, `not-run`,
`not-applicable`; `runs` is a count or `null`. Missing cells read "not
run". Targets with `hosted: true` always read "not run".

## `planted.json`

```json
{
  "v": 1, "generated_by": "...", "generated_at": "...",
  "checkers": ["anomaly", "elle", "adya"],
  "bugs": [{ "id": "skip-predicate-lock", "description": "...", "results": { "anomaly": "detected", "elle": "missed" } }]
}
```

`results` maps each checker in `checkers` to `detected`, `missed` or
`not-run`; a checker missing from `results` reads "not run".

## `bench.json`

```json
{
  "v": 1, "generated_by": "...", "generated_at": "...",
  "machine": "6 CPUs, 11 GiB RAM",
  "rows": [{ "checker": "anomaly", "workload": "d-100k", "ops": 100000, "seconds": 1.9, "ops_per_sec": 52631 }]
}
```

`seconds` and `ops_per_sec` are `null` when a checker was not run or did
not finish.
Rows are grouped by `workload`, one bar per checker.

## `enumeration.json`

```json
{
  "v": 1, "generated_by": "...", "generated_at": "...",
  "bounds": [{ "name": "max transactions", "value": 3 }],
  "families": [
    { "family": "a", "histories": 120000, "oracle_inconsistent": 4100, "reported": 3900,
      "false_positives": 0, "completeness": 0.951 }
  ]
}
```

`completeness` is `reported / oracle_inconsistent` as computed by the
generator (a number in `[0, 1]`), or `null` when undefined. The soundness
card shows `histories` and `false_positives` per family; the completeness
card shows the other three columns.

## `elle.json`

```json
{
  "v": 1, "generated_by": "...", "generated_at": "...",
  "rows": [{ "family": "d", "histories": 1000, "agree": 998, "anomaly_only": 2, "elle_only": 0 }]
}
```
