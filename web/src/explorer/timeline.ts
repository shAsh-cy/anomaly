/**
 * Layout math for the operation timeline: one lane per process (or
 * session, grouped into rows when there are more than fit), one bar per
 * transaction from invoke to completion, and tick marks for the operations
 * a proof cites. Pure functions; the canvas renderer only draws what this
 * returns. The input is bounded: the witness cycle, or at most the window's
 * cap of transactions from the timeline worker.
 */
import type { Op, TxnRef } from "../gen/types";
import { laneCount, laneOf, laneRange } from "../overview/aggregate";
import { axisTicks } from "../overview/axis";

export { niceStep } from "../overview/axis";

export type LaneMode = "process" | "session";

export interface TimelineBarInput {
  /** The invoke operation's index; identifies the transaction. */
  id: number;
  /** Transaction number when it belongs to the anomaly, else null. */
  txn: number | null;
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
  /** Fixed time range (the brushed window); default: the bars' range plus 4%. */
  domain?: [number, number];
  /** Time that tick labels count from; default: the earliest event. */
  origin?: number;
  /** Thinnest lane before keys share rows. */
  minLane?: number;
}

export interface Lane {
  key: number;
  label: string;
  y: number;
  h: number;
}

export interface Bar {
  id: number;
  txn: number | null;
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
      id: t.invoke,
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

function timeRange(bars: readonly TimelineBarInput[], marks: readonly TimelineMarkInput[]): [number, number] | null {
  let t0 = Infinity;
  let t1 = -Infinity;
  const see = (t: number | null): void => {
    if (t === null) return;
    t0 = Math.min(t0, t);
    t1 = Math.max(t1, t);
  };
  for (const b of bars) {
    see(b.start);
    see(b.end);
  }
  for (const m of marks) see(m.time);
  return t0 === Infinity ? null : [t0, t1];
}

function laneLabel(mode: LaneMode, first: number, last: number): string {
  return first === last ? `${mode} ${first}` : `${first} to ${last}`;
}

export function layoutTimeline(
  bars: readonly TimelineBarInput[],
  marks: readonly TimelineMarkInput[],
  opts: LayoutOptions,
): TimelineLayout {
  const gutter = opts.gutter ?? 88;
  const axis = opts.axis ?? 22;
  const range = timeRange(bars, marks);
  if (range === null && opts.domain === undefined) return { lanes: [], bars: [], marks: [], ticks: [], domain: [0, 0] };
  let [t0, t1] = opts.domain ?? range ?? [0, 0];
  if (t1 === t0) {
    t0 -= 1;
    t1 += 1;
  }
  const pad = opts.domain === undefined ? (t1 - t0) * 0.04 : 0;
  const d0 = t0 - pad;
  const d1 = t1 + pad;
  const plotW = Math.max(1, opts.width - gutter - 8);
  const x = (t: number): number => gutter + ((t - d0) / (d1 - d0)) * plotW;
  const clip = (v: number): number => Math.min(gutter + plotW, Math.max(gutter, v));

  const keyOf = (b: TimelineBarInput): number => (opts.laneMode === "process" ? b.process : b.session);
  const keys = [...new Set(bars.map(keyOf))].sort((a, b) => a - b);
  const room = opts.height - axis;
  const nLanes = laneCount(keys.length, room / (opts.minLane ?? 12));
  const laneH = Math.max(opts.minLane ?? 12, room / Math.max(1, nLanes));
  const lanes: Lane[] = Array.from({ length: keys.length === 0 ? 0 : nLanes }, (_, i) => {
    const [a, b] = laneRange(i, keys.length, nLanes);
    return { key: keys[a] ?? i, label: laneLabel(opts.laneMode, keys[a] ?? a, keys[b] ?? b), y: i * laneH, h: laneH };
  });
  const rank = new Map(keys.map((k, i) => [k, i]));
  const laneFor = (b: TimelineBarInput): number => laneOf(rank.get(keyOf(b)) ?? 0, keys.length, nLanes);

  const outBars: Bar[] = [];
  const barH = Math.min(22, laneH * 0.56);
  for (const b of bars) {
    if (b.start === null) continue;
    const lane = laneFor(b);
    const x0 = clip(x(b.start));
    outBars.push({
      id: b.id,
      txn: b.txn,
      lane,
      x0,
      x1: Math.max(x0 + 3, clip(x(b.end ?? d1))),
      y: lane * laneH + (laneH - barH) / 2,
      h: barH,
      open: b.end === null,
      outcome: b.outcome,
    });
  }

  const outMarks: Mark[] = marks.filter((m) => m.time >= d0 && m.time <= d1).map((m) => {
    const bar = bars.find((b) => b.txn !== null && b.txn === m.txn);
    const lane = bar === undefined ? null : laneFor(bar);
    const y0 = lane === null ? 0 : lane * laneH + 2;
    const y1 = lane === null ? lanes.length * laneH : (lane + 1) * laneH - 2;
    return { op: m.op, txn: m.txn, x: x(m.time), y0, y1 };
  });

  const origin = opts.origin ?? range?.[0] ?? t0;
  const ticks = axisTicks(d0, d1, origin, gutter, plotW);
  return { lanes, bars: outBars, marks: outMarks, ticks, domain: [d0, d1] };
}

/** Which bar, if any, is under the point (for hover). */
export function hitBar(layout: TimelineLayout, px: number, py: number): Bar | null {
  for (const b of layout.bars) {
    if (px >= b.x0 - 3 && px <= b.x1 + 3 && py >= b.y - 4 && py <= b.y + b.h + 4) return b;
  }
  return null;
}
