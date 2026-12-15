// docs/PLANTED_BUGS.md and web/public/data/planted.json from
// evidence/planted/results.json (written by `anomaly plant`).
import { type Json, type Obj, a, generatedAt, n, o, pct, readObj, rel, s, table, writeJson, writeText } from "./lib.ts";

const SELF = "node scripts/gen/all.ts";

function cell(t: Obj): string {
  const ran = n(t["ran"]) ?? 0;
  if (ran === 0) return "not run";
  const det = n(t["detected"]) ?? 0;
  return `${det}/${ran} (${pct(det, ran)})`;
}

function median(t: Obj): string {
  const m = n(t["median_first_ops"]);
  return m === null ? "-" : String(m);
}

function classes(t: Obj): string {
  const c = o(t["classes"]);
  const parts = Object.keys(c).map((k) => `${k} (${n(c[k]) ?? 0})`);
  return parts.length === 0 ? "-" : parts.join(", ");
}

/** Runs of one bug that violate some model, and the models violated. */
function anyModel(runs: Json[], bug: string): { hits: number; total: number; models: Obj } {
  let hits = 0;
  let total = 0;
  const models: Obj = {};
  for (const r of runs.map(o)) {
    if (s(o(r["run"])["bug"]) !== bug) continue;
    total++;
    const v = a(o(r["anomaly"])["violated_models"]).map(s);
    if (v.length > 0) hits++;
    for (const m of v) models[m] = (n(models[m]) ?? 0) + 1;
  }
  return { hits, total, models };
}

function mainTable(bugs: Obj[]): string {
  const rows = bugs.map((b) => {
    const ck = o(b["checkers"]);
    const an = o(ck["anomaly"]);
    return [
      s(b["bug"]),
      `${s(b["level"])} (${s(b["claimed_model"])})`,
      cell(an),
      median(an),
      cell(o(ck["adya"])),
      median(o(ck["adya"])),
      cell(o(ck["elle"])),
      `${n(an["predicted_class_fired"]) ?? 0}/${n(an["detected"]) ?? 0}`,
      classes(an),
    ];
  });
  return table(
    ["Bug", "Level (claimed model)", "Anomaly", "Anomaly median ops", "adya", "adya median ops", "Elle", "Predicted class fired", "Classes fired (Anomaly)"],
    rows,
  );
}

function familyTable(bugs: Obj[]): string {
  const rows: string[][] = [];
  for (const b of bugs) {
    for (const f of a(b["by_family"]).map(o)) {
      const ck = o(f["checkers"]);
      rows.push([s(b["bug"]), s(f["family"]), cell(o(ck["anomaly"])), cell(o(ck["adya"])), classes(o(ck["adya"]))]);
    }
  }
  return table(["Bug", "Family", "Anomaly", "adya", "Classes reported by adya"], rows);
}

function anyModelTable(bugs: Obj[], runs: Json[]): string {
  const rows = bugs.map((b) => {
    const r = anyModel(runs, s(b["bug"]));
    const ms = Object.keys(r.models).map((k) => `${k} (${n(r.models[k]) ?? 0})`);
    return [s(b["bug"]), `${r.hits}/${r.total}`, ms.length === 0 ? "-" : ms.join(", ")];
  });
  return table(["Bug", "Runs violating some model", "Models violated (runs)"], rows);
}

function controlsTable(controls: Obj[]): string {
  const rows = controls.map((c) => {
    const ck = o(c["checkers"]);
    const fam = c["slow_replicas"] === true ? `${s(c["family"])}, slow replicas` : s(c["family"]);
    return [`${s(c["level"])} (${s(c["claimed_model"])})`, fam, cell(o(ck["anomaly"])), cell(o(ck["adya"])), cell(o(ck["elle"]))];
  });
  return table(["Level (claimed model)", "Family", "Anomaly detections", "adya detections", "Elle detections"], rows);
}

function predictions(bugs: Obj[]): string {
  const lines: string[] = [];
  for (const b of bugs) {
    const an = o(o(b["checkers"])["anomaly"]);
    const det = n(an["detected"]) ?? 0;
    const fired = n(an["predicted_class_fired"]) ?? 0;
    const predicted = a(b["predicted"]).map(s).join(", ");
    if (det === 0) {
      lines.push(`- ${s(b["bug"])}: not detected against ${s(b["claimed_model"])} in any run (predicted ${predicted}).`);
    } else if (fired < det) {
      lines.push(`- ${s(b["bug"])}: predicted ${predicted}; it fired in ${fired} of ${det} detecting runs. Classes that fired: ${classes(an)}.`);
    }
  }
  return lines.length === 0 ? "None.\n" : lines.join("\n") + "\n";
}

function timingTable(t: Obj | null): string {
  if (t === null) return "No timings file.\n";
  const rows = a(t["bugs"]).map(o).map((b) => {
    const ck = o(b["checkers"]);
    const f = (k: string): string => {
      const m = n(o(ck[k])["median_seconds"]);
      return m === null ? "-" : (m * 1000).toFixed(2);
    };
    return [s(b["bug"]), f("anomaly"), f("adya")];
  });
  return (
    `Wall time ${(n(t["wall_seconds"]) ?? 0).toFixed(0)} s with ${n(t["threads"]) ?? 0} threads; load average ` +
    `${s(t["load_average_start"])} at the start and ${s(t["load_average_end"])} at the end (shared host, so times are noisy).\n\n` +
    table(["Bug", "Anomaly median ms per history (full check)", "adya median ms per history (process)"], rows)
  );
}

/** Mutated runs where exactly one of Anomaly and adya detects the bug. */
function disagreements(runs: Json[]): string {
  const adyaOnly: string[] = [];
  const anomalyOnly = new Map<string, Map<string, number>>();
  for (const x of runs.map(o)) {
    const id = o(x["run"]);
    if (s(id["bug"]) === "control") continue;
    const ad = o(x["adya"]);
    const an = o(x["anomaly"]);
    if (s(ad["status"]) === "not-run") continue;
    const adya = s(ad["status"]) === "invalid";
    const core = an["detected"] === true;
    const name = `${s(id["bug"])}-${s(id["level"])}-${s(id["family"])}-seed${n(id["seed"]) ?? 0}`;
    if (adya && !core) {
      const cls = a(ad["anomalies"]).map(s).join(", ");
      adyaOnly.push(`- \`evidence/planted/histories/${name}.jsonl\`: adya ${cls}`);
    } else if (core && !adya) {
      const bug = s(id["bug"]);
      const m = anomalyOnly.get(bug) ?? new Map<string, number>();
      for (const c of a(an["classes"]).map(s)) m.set(c, (m.get(c) ?? 0) + 1);
      m.set("", (m.get("") ?? 0) + 1);
      anomalyOnly.set(bug, m);
    }
  }
  const only = [...anomalyOnly].map(([b, m]) => {
    const cls = [...m].filter(([c]) => c !== "").map(([c, k]) => `${c} ${k}`).join(", ");
    return `- ${b}: ${m.get("") ?? 0} runs (${cls})`;
  });
  return (
    `Anomaly detects and adya does not:\n\n${only.length === 0 ? "None." : only.join("\n")}\n\n` +
    `adya detects and Anomaly does not: ${adyaOnly.length} runs.\n\n` +
    (adyaOnly.length === 0 ? "" : adyaOnly.join("\n") + "\n\n") +
    "Every disagreement history is kept under `evidence/planted/histories/`. The adya-only runs are explained in `docs/ORACLES.md`, with the classes above.\n"
  );
}

/** Detection cell of one bug, or "not in this run" when it was not run. */
function bugCell(bugs: Obj[], code: string): string {
  const b = bugs.find((x) => s(x["bug"]) === code);
  if (b === undefined) return "not in this run";
  return cell(o(o(b["checkers"])["anomaly"]));
}

/**
 * The decision for each bug that was never or rarely detected at the
 * level's claimed model (docs/PLANTED_BUGS_DESIGN.md, "Decisions for
 * bugs not detected at the claimed model"), with this run's numbers.
 */
function decisions(bugs: Obj[], p: Obj): string {
  return [
    `- B4 (stale snapshot): snapshot isolation does not order a transaction after commits that finished before it started, so a lagging snapshot is invisible against \`snapshot-isolation\`. The engine's SI level takes its snapshot at the current clock, so it provides strong session snapshot isolation, and a client sees the lag when a session's next transaction misses the session's own last commit. B4 is therefore judged against \`strong-session-snapshot-isolation\`, and so is its control, except on family E, whose replica reads lag by design and which stays at \`snapshot-isolation\`. Anomaly: ${bugCell(bugs, "B4")}.`,
    `- P6 (weak locking read): at read committed the only effect a client can see is a lost update or write skew through a row read \`FOR UPDATE\`, a \`G-single\` or \`G2-item\` cycle that read committed allows; only cursor stability, which no checker here models, forbids it. Kept at read committed and reported as not observable against the claimed model. Anomaly: ${bugCell(bugs, "P6")}. Its histories do violate stronger models (table above), but read committed allows those cycles in general, so judging P6 against a stronger model would not single out the bug.`,
    `- B7 (replica long fork): the replicas usually apply each commit before a second independent one is pending, so the fork rarely forms. B7 runs with slow replicas, a fault profile of the replication link (replica applies may run at ${n(p["slow_replica_apply_permille"]) ?? 0} per mille of scheduler steps); the mutation is unchanged, and its control runs with the same profile. Anomaly: ${bugCell(bugs, "B7")}.`,
  ].join("\n") + "\n";
}

/** Generate the markdown table and planted.json. */
export function planted(): string[] {
  const r = readObj(rel("evidence/planted/results.json"));
  if (r === null) return ["evidence/planted/results.json missing: planted outputs not written"];
  const t = readObj(rel("evidence/planted/timings.json"));
  const bugs = a(r["bugs"]).map(o);
  const controls = a(r["controls"]).map(o);
  const runs = a(r["runs"]);
  const p = o(r["params"]);
  const ck = o(r["checkers"]);
  const fp = o(r["false_positives"]);
  const kept = a(r["histories"]).map(o).map((h) => `- ${s(h["bug"])}: \`evidence/planted/${s(h["file"])}\` (claimed model ${s(h["claimed_model"])}; ${s(h["kind"])})`);
  const md = [
    "# Planted bugs: detection results\n",
    `Generated by \`${SELF}\` from \`evidence/planted/results.json\`, which was written by \`${s(r["generated_by"])}\`. Do not edit by hand.\n`,
    `Parameters: ${n(p["seeds"]) ?? 0} seeds per configuration, ${n(p["budget_txns"]) ?? 0} transactions per run, ${n(p["processes"]) ?? 0} client processes, ${n(p["abort_permille"]) ?? 0} per mille client aborts, ${n(p["replicas_family_e"]) ?? 0} replicas in family E. Each bug runs at the level it targets on every family that can expose it (\`docs/PLANTED_BUGS_DESIGN.md\`; the configuration table is \`crates/anomaly-cli/src/plant/config.rs\`).\n`,
    `Checkers: ${s(ck["anomaly"])}; ${s(ck["adya"])} on the item projection; Elle: ${s(ck["elle"])}.\n`,
    "Detection means the checker reports the history inconsistent with the model the engine level claims (read committed, snapshot isolation or serializable); B4 is judged against strong session snapshot isolation outside family E and B7 runs with slow replicas (see \"Decisions for bugs not detected at the claimed model\" below). Median ops is the shortest prefix of the history, in operations (invocations and completions), on which the checker still detects the bug, found by bisection, median over detecting runs.\n",
    "## Per bug\n",
    mainTable(bugs),
    "\n## Per bug and family\n",
    familyTable(bugs),
    "\n## Anomaly against every model\n",
    "Runs whose history Anomaly finds inconsistent with at least one of its eight models, whether or not that is the claimed one.\n\n",
    anyModelTable(bugs, runs),
    "\n## Controls (no mutation)\n",
    `Any detection here is a false positive. Totals: Anomaly ${n(fp["anomaly"]) ?? 0}, adya ${n(fp["adya"]) ?? 0}.\n\n`,
    controlsTable(controls),
    "\n## Wrong or missed predictions\n",
    predictions(bugs),
    "\n## Decisions for bugs not detected at the claimed model\n",
    "Recorded in `docs/PLANTED_BUGS_DESIGN.md`; the mutations themselves are unchanged.\n\n",
    decisions(bugs, p),
    "\n## Checker disagreements\n",
    disagreements(runs),
    "\n## Replayable histories\n",
    "The first detecting history per bug, any control with a detection, and every run where the checkers disagree:\n\n",
    kept.join("\n") + "\n",
    "\nReplay with `anomaly check <file>`.\n",
    "\n## Checker time\n",
    timingTable(t),
  ].join("\n");
  writeText(rel("docs/PLANTED_BUGS.md"), md);
  const data: Json = {
    v: 1,
    generated_by: `${s(r["generated_by"])}; ${SELF}`,
    generated_at: generatedAt(),
    checkers: ["anomaly", "adya", "elle"],
    bugs: bugs.map((b) => {
      const c = o(b["checkers"]);
      const res = (k: string): string => {
        const t2 = o(c[k]);
        if ((n(t2["ran"]) ?? 0) === 0) return "not-run";
        return (n(t2["detected"]) ?? 0) > 0 ? "detected" : "missed";
      };
      return {
        id: s(b["bug"]),
        description: `${s(b["description"])}. Level ${s(b["level"])}; detections: Anomaly ${cell(o(c["anomaly"]))}, adya ${cell(o(c["adya"]))}.`,
        results: { anomaly: res("anomaly"), adya: res("adya"), elle: res("elle") },
      };
    }),
  };
  writeJson(rel("web/public/data/planted.json"), data);
  return ["docs/PLANTED_BUGS.md", "web/public/data/planted.json"];
}
