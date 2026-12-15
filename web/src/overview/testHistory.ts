/** Synthetic format-2 histories for overview tests. */
export const HEADER = '{"v":2,"workload":"d","tables":["t"],"indexed":[],"target":"x","seed":1}';

export interface TestTxn {
  process: number;
  session: number;
  start: number;
  /** Completion time and type; omitted for no completion. */
  end?: number;
  type?: "ok" | "fail" | "info";
}

/** A JSONL history from transactions, operations ordered by time. */
export function jsonl(txns: readonly TestTxn[]): string {
  const ops: { time: number; process: number; session: number; type: string }[] = [];
  for (const t of txns) {
    ops.push({ time: t.start, process: t.process, session: t.session, type: "invoke" });
    if (t.end !== undefined) ops.push({ time: t.end, process: t.process, session: t.session, type: t.type ?? "ok" });
  }
  ops.sort((a, b) => a.time - b.time);
  const lines = ops.map((o, index) =>
    JSON.stringify({ index, process: o.process, session: o.session, type: o.type, time: o.time, txn: [{ f: "r", tbl: 0, id: 1, out: null }] }),
  );
  return [HEADER, ...lines].join("\n") + "\n";
}
