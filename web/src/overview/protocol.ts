/** Typed messages between the page and the timeline worker. */
import type { Grid, GridRequest, WindowTxns } from "./aggregate";

/** What the page needs to know about a loaded history. */
export interface HistoryMeta {
  ops: number;
  /** Distinct session ids, ascending. */
  sessionIds: Uint32Array;
  /** Distinct process ids, ascending. */
  processIds: Uint32Array;
  t0: number;
  t1: number;
  /** Operations per type: invoke, ok, fail, info. */
  kinds: [number, number, number, number];
  txns: number;
  /** Lines that were not operations. */
  skipped: number;
  /** Reading and indexing time in the worker, milliseconds. */
  loadMs: number;
}

export interface WindowRequest {
  t0: number;
  t1: number;
  /** Above this many transactions the window comes back aggregated. */
  maxBars: number;
  /** Grid shape for the aggregated answer. */
  grid: Omit<GridRequest, "t0" | "t1">;
}

export type ToTimeline =
  | { type: "load"; id: number; source: Blob | string }
  | { type: "grid"; id: number; load: number; req: GridRequest }
  | { type: "window"; id: number; load: number; req: WindowRequest };

export type LoadFailure = "not-jsonl" | "unreadable";

export interface WindowReply {
  t0: number;
  t1: number;
  /**
   * Transactions in the window, or null when there were more than
   * `maxBars`. Their `session` and `process` are ids, not ranks.
   */
  txns: WindowTxns | null;
  /** The window aggregated, when `txns` is null. */
  grid: Grid | null;
  ms: number;
}

export type FromTimeline =
  | { type: "loaded"; id: number; meta: HistoryMeta }
  | { type: "load-failed"; id: number; reason: LoadFailure }
  | { type: "grid"; id: number; grid: Grid; ms: number }
  | { type: "window"; id: number; window: WindowReply }
  /** A grid or window request for a history that is no longer loaded. */
  | { type: "stale"; id: number };
