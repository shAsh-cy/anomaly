// @vitest-environment node
import { describe, expect, it } from "vitest";
import { KIND, OPEN, parseColumns, readOp } from "./columns";
import { HEADER, jsonl } from "./testHistory";

function cols(text: string) {
  const r = parseColumns(text);
  if (!r.ok) throw new Error(r.reason);
  return r.columns;
}

describe("history columns", () => {
  it("reads operations, ranks sessions and processes, and counts kinds", () => {
    const c = cols(
      jsonl([
        { process: 7, session: 30, start: 10, end: 20 },
        { process: 2, session: 10, start: 12, end: 40, type: "fail" },
        { process: 7, session: 30, start: 25, end: 26, type: "info" },
        { process: 9, session: 20, start: 50 },
      ]),
    );
    expect(c.n).toBe(7);
    expect([...c.sessionIds]).toEqual([10, 20, 30]);
    expect([...c.processIds]).toEqual([2, 7, 9]);
    expect(c.kinds).toEqual([4, 1, 1, 1]);
    expect([c.t0, c.t1]).toEqual([10, 50]);
    expect(c.session[0]).toBe(2);
    expect(c.kind[0]).toBe(KIND.invoke);
    expect(c.skipped).toBe(0);
  });

  it("pairs invokes with completions per process and sorts transactions by start", () => {
    const c = cols(
      jsonl([
        { process: 1, session: 1, start: 5, end: 9, type: "fail" },
        { process: 0, session: 0, start: 1, end: 30 },
        { process: 2, session: 2, start: 7 },
      ]),
    );
    const t = c.txns;
    expect(t.n).toBe(3);
    expect([...t.start]).toEqual([1, 5, 7]);
    expect([...t.end].map((x) => (Number.isNaN(x) ? null : x))).toEqual([30, 9, null]);
    expect([...t.outcome]).toEqual([KIND.ok, KIND.fail, OPEN]);
    expect(t.maxSpan).toBe(29);
    expect([...t.invoke]).toEqual([0, 1, 2]);
  });

  it("sorts transactions whose invokes are out of time order", () => {
    const text = [
      HEADER,
      '{"index":0,"process":0,"session":0,"type":"invoke","time":50}',
      '{"index":1,"process":1,"session":1,"type":"invoke","time":10}',
      '{"index":2,"process":0,"session":0,"type":"invoke","time":60}',
    ].join("\n");
    const t = cols(text).txns;
    expect([...t.start]).toEqual([10, 50, 60]);
    // A second invoke on a process leaves the first without a completion.
    expect(Number.isNaN(t.end[1] ?? 0)).toBe(true);
  });

  it("falls back to JSON parsing when fields are out of the usual order", () => {
    expect(readOp('{"txn":[],"time":5,"type":"ok","session":2,"process":1,"index":3}')).toEqual({
      index: 3,
      process: 1,
      session: 2,
      kind: KIND.ok,
      time: 5,
    });
    expect(readOp('{"index": 3, "process": 1, "session": 2, "type":"info", "time": 5}')).toMatchObject({ kind: KIND.info });
    expect(readOp("{nope")).toBeNull();
    expect(readOp("[1]")).toBeNull();
    expect(readOp("7")).toBeNull();
    expect(readOp('{"index":1,"process":1,"session":1,"type":"weird","time":1}')).toBeNull();
    expect(readOp('{"index":-1,"process":1,"session":1,"type":"ok","time":1}')).toBeNull();
  });

  it("skips lines that are not operations and rejects other formats", () => {
    const c = cols(`${HEADER}\n\n{"bad":1}\n{"index":0,"process":0,"session":0,"type":"invoke","time":3}\n`);
    expect(c.n).toBe(1);
    expect(c.skipped).toBe(1);
    expect(parseColumns("{:type :invoke}")).toEqual({ ok: false, reason: "not-jsonl" });
    expect(parseColumns("")).toEqual({ ok: false, reason: "not-jsonl" });
    const empty = cols(HEADER);
    expect([empty.n, empty.t0, empty.t1, empty.txns.n]).toEqual([0, 0, 0, 0]);
  });
});
