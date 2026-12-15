/**
 * Aggregation of operations into a lanes-by-columns grid for drawing, and
 * the window query of the detailed timeline. Runs in the timeline worker;
 * the page receives typed arrays and does no per-operation work.
 */
import { type Columns, KIND, type Txns } from "./columns";

/** Values per grid cell: operations, then ok, fail and info completions. */
export const CELL = 4;

export interface GridRequest {
  /** Time range covered by the columns. */
  t0: number;
  t1: number;
  /** Pixel columns. */
  bins: number;
  /** Most lanes the caller can draw; keys are grouped when there are more. */
  maxLanes: number;
  /** Lane key: session or process. */
  by: "session" | "process";
}

export interface Grid {
  t0: number;
  t1: number;
  bins: number;
  lanes: number;
  /** Distinct lane keys (sessions or processes) before grouping. */
  keys: number;
  /** `lanes * bins * CELL` counts, lane-major. */
  cells: Uint32Array;
  /** Largest operation count of any cell. */
  max: number;
}

/** Number of lanes for `keys` distinct keys and room for `maxLanes`. */
export function laneCount(keys: number, maxLanes: number): number {
  return Math.max(1, Math.min(keys, Math.max(1, Math.floor(maxLanes))));
}

/** Lane of the key with rank `r` when `keys` keys share `lanes` lanes. */
export function laneOf(r: number, keys: number, lanes: number): number {
  return keys <= lanes ? r : Math.floor((r * lanes) / keys);
}

/** First and last key rank in `lane`, inverse of `laneOf`. */
export function laneRange(lane: number, keys: number, lanes: number): [number, number] {
  if (keys <= lanes) return [lane, lane];
  const first = Math.ceil((lane * keys) / lanes);
  const last = Math.ceil(((lane + 1) * keys) / lanes) - 1;
  return [first, last];
}

/** Column of time `t` in `[t0, t1]` split into `bins` columns. */
export function binOf(t: number, t0: number, t1: number, bins: number): number {
  if (t1 <= t0) return 0;
  return Math.min(bins - 1, Math.max(0, Math.floor(((t - t0) / (t1 - t0)) * bins)));
}

export function aggregate(c: Columns, req: GridRequest): Grid {
  const bins = Math.max(1, Math.floor(req.bins));
  const keyOf = req.by === "session" ? c.session : c.process;
  const keys = req.by === "session" ? c.sessionIds.length : c.processIds.length;
  const lanes = laneCount(keys, req.maxLanes);
  const cells = new Uint32Array(lanes * bins * CELL);
  const { t0, t1 } = req;
  const scale = t1 > t0 ? bins / (t1 - t0) : 0;
  for (let i = 0; i < c.n; i++) {
    const t = c.time[i] ?? 0;
    if (t < t0 || t > t1) continue;
    const b = Math.min(bins - 1, Math.floor((t - t0) * scale));
    const cell = (laneOf(keyOf[i] ?? 0, keys, lanes) * bins + b) * CELL;
    cells[cell] = (cells[cell] ?? 0) + 1;
    const k = c.kind[i] ?? 0;
    if (k !== KIND.invoke) cells[cell + k] = (cells[cell + k] ?? 0) + 1;
  }
  let max = 0;
  for (let j = 0; j < cells.length; j += CELL) max = Math.max(max, cells[j] ?? 0);
  return { t0, t1, bins, lanes, keys, cells, max };
}

/** Transactions overlapping a window, as columns. */
export interface WindowTxns {
  n: number;
  start: Float64Array;
  end: Float64Array;
  session: Uint32Array;
  process: Uint32Array;
  outcome: Uint8Array;
  invoke: Uint32Array;
}

/** Index of the first transaction starting at or after `t`. */
export function lowerBound(start: Float64Array, t: number): number {
  let lo = 0;
  let hi = start.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if ((start[mid] ?? 0) < t) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/**
 * Indices of transactions that overlap `[t0, t1]`, or null when there are
 * more than `max`. A transaction without a completion runs to the end of
 * the history.
 */
export function overlapping(x: Txns, open: Uint32Array, t0: number, t1: number, max: number): number[] | null {
  const out: number[] = [];
  const from = lowerBound(x.start, t0 - x.maxSpan);
  const to = lowerBound(x.start, t1 + Number.MIN_VALUE);
  for (let j = from; j < to; j++) {
    const end = x.end[j] ?? NaN;
    if (Number.isNaN(end) || end >= t0) {
      if (out.length === max) return null;
      out.push(j);
    }
  }
  // Open transactions that started before the scan range.
  for (const j of open) {
    if (j >= from) break;
    if (out.length === max) return null;
    out.push(j);
  }
  return out;
}

/** Indices of transactions without a completion, ascending. */
export function openTxns(x: Txns): Uint32Array {
  const out: number[] = [];
  for (let j = 0; j < x.n; j++) if (Number.isNaN(x.end[j] ?? 0)) out.push(j);
  return Uint32Array.from(out);
}

/** The transactions at `idx`, with session and process ranks mapped back to ids. */
export function pick(x: Txns, idx: readonly number[], sessionIds: Uint32Array, processIds: Uint32Array): WindowTxns {
  const take = <T extends Float64Array | Uint32Array | Uint8Array>(src: T, make: (n: number) => T): T => {
    const dst = make(idx.length);
    idx.forEach((j, k) => {
      dst[k] = src[j] ?? 0;
    });
    return dst;
  };
  const ids = (ranks: Uint32Array, table: Uint32Array): Uint32Array => Uint32Array.from(ranks, (r) => table[r] ?? r);
  return {
    n: idx.length,
    start: take(x.start, (n) => new Float64Array(n)),
    end: take(x.end, (n) => new Float64Array(n)),
    session: ids(take(x.session, (n) => new Uint32Array(n)), sessionIds),
    process: ids(take(x.process, (n) => new Uint32Array(n)), processIds),
    outcome: take(x.outcome, (n) => new Uint8Array(n)),
    invoke: take(x.invoke, (n) => new Uint32Array(n)),
  };
}
