// @vitest-environment node
import { describe, expect, it } from "vitest";
import { laneLabels, laneName, rankOf, summary } from "./labels";
import type { HistoryMeta } from "./protocol";

const meta = (over: Partial<HistoryMeta> = {}): HistoryMeta => ({
  ops: 20_400,
  sessionIds: Uint32Array.from([1, 2, 3]),
  processIds: Uint32Array.from([1, 2, 3]),
  t0: 0,
  t1: 10,
  kinds: [10_200, 10_000, 150, 50],
  txns: 10_200,
  skipped: 0,
  loadMs: 1,
  ...over,
});

describe("overview labels", () => {
  it("summarises the history", () => {
    expect(summary(meta(), 6)).toBe("20,400 operations, 3 sessions, 150 failed, 50 unknown outcome, 6 anomaly transactions marked");
    expect(summary(meta({ ops: 1, sessionIds: Uint32Array.from([4]), kinds: [1, 0, 0, 0] }), 0)).toBe(
      "1 operation, 1 session, no anomaly to mark",
    );
    expect(summary(meta({ ops: 0 }), 0)).toBe("no operations");
    expect(summary(meta({ kinds: [1, 1, 0, 0] }), 1)).toMatch(/1 anomaly transaction marked$/);
  });

  it("labels each session, or counts sessions and rows", () => {
    expect(laneLabels(2, 2, Uint32Array.from([4, 9]), 20)).toEqual([
      { text: "session 4", y: 0.25 },
      { text: "session 9", y: 0.75 },
    ]);
    expect(laneLabels(3, 3, Uint32Array.from([1, 2, 3]), 8)).toEqual([{ text: "3 sessions", y: 0.5 }]);
    expect(laneLabels(4000, 11, new Uint32Array(0), 3).map((l) => l.text)).toEqual(["4,000 sessions", "in 11 rows"]);
  });

  it("names lanes and finds ranks", () => {
    const ids = Uint32Array.from([3, 5, 8, 13]);
    expect(laneName(1, 4, 4, ids, "process")).toBe("process 5");
    expect(laneName(1, 4, 2, ids, "session")).toBe("8 to 13");
    expect(rankOf(ids, 8)).toBe(2);
    expect(rankOf(ids, 99)).toBe(3);
    expect(rankOf(new Uint32Array(0), 1)).toBe(0);
  });
});
