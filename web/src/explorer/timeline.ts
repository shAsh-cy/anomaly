/**
 * Layout math for the operation timeline: one lane per process (or
 * session), one bar per transaction from invoke to completion, and tick
 * marks for the operations a proof cites. Pure functions; the canvas
 * renderer only draws what this returns.
 */
import type { Op, TxnRef } from "../gen/types";
import { formatNanos } from "../lib/format";

export type LaneMode = "process" | "session";

export interface TimelineBarInput {
  txn: number;
  process: number;
  session: number;
  start: number | null;
  end: number | null;
  /** Completion type, if the completion is known. */
  outcome: Op["type"] | null;
}

export interface TimelineMarkInput {
  op: number;
  time: number;
  /** Transaction the operation belongs to, if known. */
  txn: number | null;
}

export interface LayoutOptions {
  width: number;
  height: number;
  laneMode: LaneMode;
  /** Left gutter for lane labels. */
  gutter?: number;
  /** Space below lanes for the time axis. */
  axis?: number;
}

export interface Lane {
  key: number;
  label: string;
  y: number;
  h: number;
}

export interface Bar {
  txn: number;
  lane: number;
  x0: number;
  x1: number;
  y: number;
  h: number;
  /** True when the completion is unknown: the bar runs to the domain end. */
  open: boolean;
  outcome: Op["type"] | null;
}

export interface Mark {
  op: number;
  txn: number | null;
  x: number;
  y0: number;
  y1: number;
}

export interface Tick {
  x: number;
  label: string;
}

export interface TimelineLayout {
  lanes: Lane[];
  bars: Bar[];
  marks: Mark[];
  ticks: Tick[];
  /** Time domain in nanoseconds. */
  domain: [number, number];
}

/** Build bar inputs from a cycle's transactions and the referenced ops. */
export function barsFrom(txns: readonly TxnRef[], ops: ReadonlyMap<number, Op>): TimelineBarInput[] {
  return txns.map((t) => {
    const done = t.complete === null ? undefined : ops.get(t.complete);
    return {
      txn: t.txn,
      process: t.process,
      session: t.session,
      start: ops.get(t.invoke)?.time ?? null,
      end: done?.time ?? null,
      outcome: done?.type ?? null,
    };
  });
}

/** Marks for the operations an edge's proof cites. */
export function marksFrom(
  opIndices: readonly number[],
  txns: readonly TxnRef[],
  ops: ReadonlyMap<number, Op>,
): TimelineMarkInput[] {
  const out: TimelineMarkInput[] = [];
  for (const i of opIndices) {
    const op = ops.get(i);
    if (op === undefined) continue;
    const owner = txns.find((t) => t.invoke === i || t.complete === i);
    out.push({ op: i, time: op.time, txn: owner?.txn ?? null });
  }
  return out;
}

const STEPS = [1, 2, 5];

/** Round step sizes so that about `target` ticks cover `span`. */
export function niceStep(span: number, target: number): number {
  if (span <= 0 || target <= 0) return 1;
  const raw = span / target;
  const mag = 10 ** Math.floor(Math.log10(raw));
  for (const s of STEPS) {
    if (s * mag >= raw) return s * mag;
  }
  return 10 * mag;
}

export function layoutTimeline(
  bars: readonly TimelineBarInput[],
  marks: readonly TimelineMarkInput[],
  opts: LayoutOptions,
): TimelineLayout {
  const gutter = opts.gutter ?? 88;
  const axis = opts.axis ?? 22;
  const times: number[] = [];
  for (const b of bars) {
    if (b.start !== null) times.push(b.start);
    if (b.end !== null) times.push(b.end);
  }
  for (const m of marks) times.push(m.time);
  if (times.length === 0) return { lanes: [], bars: [], marks: [], ticks: [], domain: [0, 0] };
  let t0 = Math.min(...times);
  let t1 = Math.max(...times);
  if (t1 === t0) {
    t0 -= 1;
    t1 += 1;
  }
  const pad = (t1 - t0) * 0.04;
  const d0 = t0 - pad;
  const d1 = t1 + pad;
  const plotW = Math.max(1, opts.width - gutter - 8);
  const x = (t: number): number => gutter + ((t - d0) / (d1 - d0)) * plotW;

  const keyOf = (b: TimelineBarInput): number => (opts.laneMode === "process" ? b.process : b.session);
  const keys = [...new Set(bars.map(keyOf))].sort((a, b) => a - b);
  const laneH = Math.max(12, (opts.height - axis) / Math.max(1, keys.length));
  const lanes: Lane[] = keys.map((key, i) => ({
    key,
    label: `${opts.laneMode} ${key}`,
    y: i * laneH,
    h: laneH,
  }));
  const laneIndex = new Map(keys.map((k, i) => [k, i]));

  const outBars: Bar[] = [];
  for (const b of bars) {
    if (b.start === null) continue;
    const lane = laneIndex.get(keyOf(b)) ?? 0;
    const open = b.end === null;
    const barH = Math.min(22, laneH * 0.56);
    outBars.push({
      txn: b.txn,
      lane,
      x0: x(b.start),
      x1: Math.max(x(b.start) + 3, x(b.end ?? d1)),
      y: lane * laneH + (laneH - barH) / 2,
      h: barH,
      open,
      outcome: b.outcome,
    });
  }

  const outMarks: Mark[] = marks.map((m) => {
    const bar = bars.find((b) => b.txn === m.txn);
    const lane = bar === undefined ? null : laneIndex.get(keyOf(bar));
    const y0 = lane === undefined || lane === null ? 0 : lane * laneH + 2;
    const y1 = lane === undefined || lane === null ? keys.length * laneH : (lane + 1) * laneH - 2;
    return { op: m.op, txn: m.txn, x: x(m.time), y0, y1 };
  });

  const step = niceStep(d1 - d0, Math.max(2, Math.floor(plotW / 110)));
  const ticks: Tick[] = [];
  for (let rel = 0; t0 + rel <= d1; rel += step) {
    ticks.push({ x: x(t0 + rel), label: rel === 0 ? "0" : `+${formatNanos(rel)}` });
  }
  return { lanes, bars: outBars, marks: outMarks, ticks, domain: [d0, d1] };
}

/** Which bar, if any, is under the point (for hover). */
export function hitBar(layout: TimelineLayout, px: number, py: number): Bar | null {
  for (const b of layout.bars) {
    if (px >= b.x0 - 3 && px <= b.x1 + 3 && py >= b.y - 4 && py <= b.y + b.h + 4) return b;
  }
  return null;
}
