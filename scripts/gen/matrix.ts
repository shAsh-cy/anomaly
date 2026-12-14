// web/public/data/matrix.json: which anomaly classes Anomaly reported in
// runs of each local target (no faults), from the evidence files. A class
// with an order suffix (-process, -session, -realtime) counts for its base.
import { type Json, a, generatedAt, o, readObj, rel, s, writeJson } from "./lib.ts";

const SELF = "node scripts/gen/all.ts";

export const CLASSES = [
  "G0", "G1a", "G1a-predicate", "G1b", "G1c", "G-single", "G-single-predicate",
  "G-nonadjacent", "G-nonadjacent-predicate", "G2-item", "G2", "internal",
  "internal-predicate", "predicate-mismatch", "aggregate-mismatch",
  "incompatible-order", "lifecycle-violation", "duplicate-element",
];

interface Target { id: string; label: string; hosted: boolean }

const TARGETS: Target[] = [
  { id: "refdb-ru", label: "Reference engine, read uncommitted", hosted: false },
  { id: "refdb-rc", label: "Reference engine, read committed", hosted: false },
  { id: "refdb-si", label: "Reference engine, snapshot isolation", hosted: false },
  { id: "refdb-ssi", label: "Reference engine, serializable snapshot isolation", hosted: false },
  { id: "refdb-s2pl", label: "Reference engine, strict two-phase locking", hosted: false },
  { id: "pg-rc", label: "PostgreSQL (local) READ COMMITTED", hosted: false },
  { id: "pg-rr", label: "PostgreSQL (local) REPEATABLE READ", hosted: false },
  { id: "pg-ser", label: "PostgreSQL (local) SERIALIZABLE", hosted: false },
  { id: "sqlite", label: "SQLite (local)", hosted: false },
  { id: "turso", label: "Turso engine (local)", hosted: false },
  { id: "turso-mvcc", label: "Turso engine, MVCC (local)", hosted: false },
  { id: "neon", label: "Neon (hosted)", hosted: true },
  { id: "turso-cloud", label: "Turso Cloud (hosted)", hosted: true },
  { id: "d1", label: "Cloudflare D1 (hosted)", hosted: true },
  { id: "do", label: "Cloudflare Durable Objects (hosted)", hosted: true },
];

/** Base class of a reported name. */
export function base(name: string): string {
  for (const suf of ["-realtime", "-session", "-process"]) {
    if (name.endsWith(suf)) return name.slice(0, -suf.length);
  }
  return name;
}

class Seen {
  runs = new Map<string, number>();
  hits = new Map<string, Set<string>>();
  add(target: string, classes: string[]): void {
    this.runs.set(target, (this.runs.get(target) ?? 0) + 1);
    const set = this.hits.get(target) ?? new Set<string>();
    for (const c of classes) set.add(base(c));
    this.hits.set(target, set);
  }
}

function collect(seen: Seen, sources: string[]): void {
  const planted = readObj(rel("evidence/planted/results.json"));
  if (planted !== null) {
    sources.push(s(planted["generated_by"]));
    for (const r of a(planted["runs"]).map(o)) {
      const run = o(r["run"]);
      if (s(run["bug"]) !== "control") continue;
      seen.add(`refdb-${s(run["level"])}`, a(o(r["anomaly"])["all_classes"]).map(s));
    }
  }
  const diff = readObj(rel("evidence/differential/results.json"));
  if (diff !== null) {
    sources.push(s(diff["generated_by"]));
    for (const h of a(diff["histories"]).map(o)) {
      const src = s(h["source"]);
      if (src.startsWith("refdb-")) seen.add(src, a(h["classes"]).map(s));
    }
  }
  const c2 = readObj(rel("evidence/c2/results.json"));
  if (c2 !== null) {
    sources.push(s(c2["generated_by"]));
    for (const r of a(c2["runs"]).map(o)) {
      seen.add(`pg-${s(o(r["run"])["level"])}`, a(o(r["anomaly"])["all_classes"]).map(s));
    }
  }
  const local = readObj(rel("evidence/local/results.json"));
  if (local !== null) {
    sources.push(s(local["generated_by"]));
    for (const r of a(local["runs"]).map(o)) {
      seen.add(s(o(r["run"])["target"]), a(o(r["anomaly"])["all_classes"]).map(s));
    }
  }
}

/** Write matrix.json. */
export function matrix(): string[] {
  const seen = new Seen();
  const sources: string[] = [];
  collect(seen, sources);
  const cells: Json[] = [];
  for (const t of TARGETS) {
    const runs = seen.runs.get(t.id) ?? 0;
    for (const c of CLASSES) {
      let status = "not-run";
      if (!t.hosted && runs > 0) status = seen.hits.get(t.id)?.has(c) === true ? "detected" : "not-detected";
      cells.push({ target: t.id, class: c, fault: "none", status, runs: runs > 0 && !t.hosted ? runs : null });
    }
  }
  writeJson(rel("web/public/data/matrix.json"), {
    v: 1,
    generated_by: `${sources.join("; ")}; ${SELF}`,
    generated_at: generatedAt(),
    targets: TARGETS.map((t) => ({ id: t.id, label: t.label, hosted: t.hosted })),
    classes: CLASSES,
    faults: [{ id: "none", label: "no faults" }],
    cells,
  });
  return ["web/public/data/matrix.json"];
}
