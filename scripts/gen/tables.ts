// web/public/data/{enumeration,bench,elle}.json from evidence/.
import { type Json, type Obj, a, generatedAt, n, o, readObj, rel, s, writeJson } from "./lib.ts";

const SELF = "node scripts/gen/all.ts";

/** Enumeration sets, in the order they are listed. */
export const SETS = ["tiny", "deletes", "small", "wide", "random"];

/** enumeration.json: per family over every set found in evidence/enumeration. */
export function enumeration(): string[] {
  const fams = new Map<string, { h: number; oi: number; rep: number; fp: number }>();
  const bounds: Json[] = [];
  const cmds: string[] = [];
  for (const set of SETS) {
    const r = readObj(rel(`evidence/enumeration/${set}.json`));
    if (r === null) continue;
    const src = o(r["source"]);
    cmds.push(
      s(src["kind"]) === "random"
        ? `anomaly enumerate --random ${String(n(r["histories"]) ?? 0)} --json > evidence/enumeration/${set}.json`
        : `anomaly enumerate --preset ${s(src["preset"])} --json > evidence/enumeration/${set}.json`,
    );
    bounds.push({ name: `${set}: histories`, value: n(r["histories"]) ?? 0 });
    for (const b of a(o(r["source"])["bounds"]).map(o)) {
      if (s(b["name"]) === "histories") continue;
      bounds.push({ name: `${set}: ${s(b["name"])}`, value: n(b["value"]) ?? 0 });
    }
    for (const f of a(r["families"]).map(o)) {
      const k = s(f["family"]);
      const cur = fams.get(k) ?? { h: 0, oi: 0, rep: 0, fp: 0 };
      cur.h += n(f["histories"]) ?? 0;
      cur.oi += n(f["oracle_inconsistent"]) ?? 0;
      cur.rep += n(f["reported"]) ?? 0;
      cur.fp += n(f["false_positives"]) ?? 0;
      fams.set(k, cur);
    }
  }
  if (cmds.length === 0) return ["evidence/enumeration missing: enumeration.json not written"];
  const families: Json[] = [...fams.keys()].sort().map((k) => {
    const f = fams.get(k) ?? { h: 0, oi: 0, rep: 0, fp: 0 };
    return {
      family: k,
      histories: f.h,
      oracle_inconsistent: f.oi,
      reported: f.rep,
      false_positives: f.fp,
      completeness: f.oi === 0 ? null : Math.round((f.rep / f.oi) * 10000) / 10000,
    };
  });
  writeJson(rel("web/public/data/enumeration.json"), {
    v: 1,
    generated_by: `${cmds.join("; ")}; ${SELF}`,
    generated_at: generatedAt(),
    bounds,
    families,
  });
  return ["web/public/data/enumeration.json"];
}

function median(v: Json | undefined): number | null {
  return n(o(v)["median"]);
}

/** bench.json: one row per checker, workload and size. */
export function bench(): string[] {
  const r = readObj(rel("evidence/bench/bench.json"));
  if (r === null) return ["evidence/bench/bench.json missing: bench.json not written"];
  const big = readObj(rel("evidence/bench/bench-1m.json"));
  const rows: Json[] = [];
  const row = (checker: string, workload: string, ops: number, secs: number | null): Obj => ({
    checker,
    workload,
    ops,
    seconds: secs,
    ops_per_sec: secs === null || secs <= 0 ? null : Math.round(ops / secs),
  });
  for (const x of [...a(r["rows"]), ...(big === null ? [] : a(big["rows"]))].map(o)) {
    const fam = s(x["family"]);
    const ops = n(x["ops"]) ?? 0;
    const w = `${fam}-${String(n(x["size"]) ?? 0)}`;
    rows.push(row("floor (parse and intern)", w, ops, median(x["floor_seconds"])));
    rows.push(row("anomaly", w, ops, median(x["total_seconds"])));
    if (fam === "d") {
      const ad = o(x["adya_seconds"]);
      rows.push(row("adya", w, ops, Object.keys(ad).length === 0 ? null : n(ad["median"])));
      rows.push(row("elle", w, ops, null));
    }
  }
  writeJson(rel("web/public/data/bench.json"), {
    v: 1,
    generated_by: `${s(r["generated_by"])}; ${SELF}`,
    generated_at: generatedAt(),
    machine: s(r["machine"]),
    rows,
  });
  return ["web/public/data/bench.json"];
}

/** elle.json: Elle was not run, so there are no rows. */
export function elle(): string[] {
  writeJson(rel("web/public/data/elle.json"), {
    v: 1,
    generated_by: `${SELF} (Elle not run: elle-cli not installed; see docs/ORACLES.md)`,
    generated_at: generatedAt(),
    rows: [],
  });
  return ["web/public/data/elle.json"];
}
