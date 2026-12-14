/**
 * Display-only access to a JSONL history: the header's table names and the
 * few operations a report refers to. No inference happens here; the
 * checker's report says which operations matter.
 */
import type { Anomaly, Header, Op, Report } from "../gen/types";
import { validate } from "../data/guard";
import { headerCheck, opCheck } from "../data/report";

/** Operation indices referenced by an anomaly (invoke, completion, proofs). */
export function referencedOps(anomaly: Anomaly): Set<number> {
  const needed = new Set<number>();
  for (const t of anomaly.txns) {
    needed.add(t.invoke);
    if (t.complete !== null) needed.add(t.complete);
  }
  for (const e of anomaly.edges) {
    for (const op of e.proof.ops) needed.add(op);
  }
  return needed;
}

/** Operation indices referenced by every anomaly of a report. */
export function reportOps(report: Report): Set<number> {
  const needed = new Set<number>();
  for (const a of report.anomalies) {
    for (const i of referencedOps(a)) needed.add(i);
  }
  return needed;
}

export interface HistoryExcerpt {
  header: Header | null;
  /** Referenced operations by index. */
  ops: Map<number, Op>;
}

const INDEX = /"index"\s*:\s*(\d+)/;

/**
 * Read the header and the operations whose `index` is in `needed`. Lines
 * are scanned with a cheap pattern first; only matching lines are parsed.
 * Lines that fail to parse are skipped (the checker reports parse errors).
 */
export function excerpt(text: string, needed: ReadonlySet<number>): HistoryExcerpt {
  const ops = new Map<number, Op>();
  let header: Header | null = null;
  let sawHeader = false;
  let start = 0;
  while (start < text.length) {
    let end = text.indexOf("\n", start);
    if (end === -1) end = text.length;
    const line = text.slice(start, end).trim();
    start = end + 1;
    if (line === "") continue;
    if (!sawHeader) {
      sawHeader = true;
      const parsed = parseLine(line);
      const h = validate(headerCheck, parsed);
      header = h.ok ? h.value : null;
      continue;
    }
    if (needed.size === ops.size) break;
    const m = INDEX.exec(line);
    if (m?.[1] === undefined || !needed.has(Number(m[1]))) continue;
    const op = validate(opCheck, parseLine(line));
    if (op.ok) ops.set(op.value.index, op.value);
  }
  return { header, ops };
}

function parseLine(line: string): unknown {
  try {
    return JSON.parse(line) as unknown;
  } catch {
    return undefined;
  }
}
