import { describe, expect, it } from "vitest";
import type { Justification, WitnessEdge } from "../gen/types";
import { bracket, narrateEdge, narrateEdges, orList, predText, tableName, versionName } from "./narrate";
import { anomalyOf, SCENARIOS } from "../test/fixtures";

const ctx = { tables: ["t0"] };
const proof = (p: Partial<Justification>): Justification => ({
  rule: "item-ww",
  tbl: 0,
  row: 7,
  pred: null,
  versions: [],
  candidates: null,
  observed: null,
  ops: [],
  ...p,
});
const edge = (e: Partial<WitnessEdge>, p: Partial<Justification>): WitnessEdge => ({
  from: 4,
  to: 9,
  kind: "rw",
  source: "item",
  ...e,
  proof: proof(p),
});
const v = (token: number | null, sat: boolean | null, writer: number | null, tombstone = false) => ({
  token,
  sat,
  writer,
  tombstone,
  attr: null,
});

describe("narration from fixture proofs", () => {
  it("renders the predicate miss scenario step by step", () => {
    const steps = narrateEdges(anomalyOf(SCENARIOS.miss).edges, ctx);
    expect(steps.map((s) => s.title)).toEqual(["T2 rw T3", "T3 wr T2"]);
    expect(steps[0]?.basis).toBe("predicate, rule H4-hi");
    expect(steps[0]?.sentences).toEqual([
      "T2 read rows of t0 with attr >= 3 and did not return row 7.",
      "Row 7 versions [absent, 11, 12] do not match and [13] does, so T2 read absent, 11 or 12 and precedes T3, which wrote 13.",
    ]);
    expect(steps[1]?.sentences).toEqual(["T2 read row 3 of t0 and saw the version T3 wrote (version 31)."]);
  });

  it("renders order edges", () => {
    const steps = narrateEdges(anomalyOf(SCENARIOS.realtime).edges, ctx);
    expect(steps[0]?.sentences[0]).toBe("T1 wrote row 1 of t0, and T2 wrote a later version of it.");
    expect(steps[2]?.basis).toBe("order, rule Realtime");
    expect(steps[2]?.sentences[0]).toBe("T0 completed before T1 was invoked (real-time order).");
  });

  it("renders the example sentence for H4-hi", () => {
    const e = edge(
      { source: "predicate" },
      {
        rule: "H4-hi",
        pred: { lo: 3 },
        versions: [v(1, false, 2), v(2, false, 3), v(3, true, 9)],
        candidates: [0, 1],
      },
    );
    expect(narrateEdge(e, 0, ctx).sentences.join(" ")).toBe(
      "T4 read rows of t0 with attr >= 3 and did not return row 7. Row 7 versions [1, 2] do not match and [3] does, so T4 read 1 or 2 and precedes T9, which wrote 3.",
    );
  });

  it("renders H4-lo, H1, item-rw, H6, H7 and session rules", () => {
    const lo = edge(
      { kind: "wr", source: "predicate" },
      { rule: "H4-lo", pred: { hi: 5 }, versions: [v(1, true, 2), v(2, false, 4), v(8, false, 9, true)], candidates: [1, 2] },
    );
    expect(narrateEdge(lo, 0, ctx).sentences[1]).toBe(
      "Row 7 versions [2, tombstone 8] do not match, so T9 read 2 or tombstone 8, no earlier than 2, which T4 wrote. T4 precedes T9.",
    );
    const h1 = edge({ kind: "wr", source: "predicate" }, { rule: "H1", pred: { lo: 1, hi: 2, grp: 3 }, versions: [v(5, true, 4)], observed: 0 });
    expect(narrateEdge(h1, 0, ctx).sentences[0]).toBe(
      "T9 read rows of t0 with attr between 1 and 2 and grp = 3 and returned row 7 (version 5), which T4 wrote.",
    );
    expect(narrateEdge(edge({}, { rule: "item-rw" }), 0, ctx).sentences[0]).toBe(
      "T4 read row 7 of t0, and T9 wrote a later version, so T4 precedes T9.",
    );
    expect(narrateEdge(edge({ kind: "wr" }, { rule: "H6", pred: { lo: 0 } }), 0, ctx).sentences[0]).toContain("included row 7 as T4 wrote it");
    expect(narrateEdge(edge({}, { rule: "H6", pred: { lo: 0 } }), 0, ctx).sentences[0]).toContain("did not include row 7");
    expect(narrateEdge(edge({ kind: "wr" }, { rule: "H7" }), 0, ctx).sentences[0]).toBe("T9 upserted row 7 of t0 on top of the version T4 wrote.");
    expect(narrateEdge(edge({ kind: "session", source: "order" }, { rule: "Session" }), 0, ctx).sentences[0]).toContain("same session");
    expect(narrateEdge(edge({ kind: "process", source: "order" }, { rule: "Process" }), 0, ctx).sentences[0]).toContain("same process");
  });

  it("formats predicates, versions, tables and lists", () => {
    expect(predText(null)).toBe("a predicate");
    expect(predText({})).toBe("any attr");
    expect(predText({ hi: 4 })).toBe("attr <= 4");
    expect(versionName(undefined)).toBe("an unknown version");
    expect(versionName(v(3, null, 1, true))).toBe("tombstone 3");
    expect(tableName(null, ctx)).toBe("the table");
    expect(tableName(4, ctx)).toBe("table 4");
    expect(bracket(["a", "b"])).toBe("[a, b]");
    expect(orList([])).toBe("nothing");
    expect(orList(["a"])).toBe("a");
    expect(orList(["a", "b", "c"])).toBe("a, b or c");
  });

  it("degrades gracefully when proof fields are missing", () => {
    const e = edge({ source: "predicate" }, { rule: "H4-hi", row: null, tbl: null, pred: null });
    expect(narrateEdge(e, 0, ctx).sentences.join(" ")).toContain("did not return the row");
    const lo = edge({ source: "predicate" }, { rule: "H4-lo" });
    expect(narrateEdge(lo, 0, ctx).sentences.join(" ")).toContain("an unknown version");
  });
});
