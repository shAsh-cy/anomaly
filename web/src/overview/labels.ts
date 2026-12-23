/** Text for the overview: the summary line, lane labels and marker lookup. */
import type { HistoryMeta } from "./protocol";
import { laneRange } from "./aggregate";

/** An anomaly transaction to mark: invoke time, session id and its name. */
export interface Marker {
  time: number;
  session: number;
  label: string;
}

const n = (v: number): string => v.toLocaleString("en-US");
const plural = (v: number, one: string, many: string): string => `${n(v)} ${v === 1 ? one : many}`;

export function summary(meta: HistoryMeta, markers: number): string {
  if (meta.ops === 0) return "no operations";
  const parts = [plural(meta.ops, "operation", "operations"), plural(meta.sessionIds.length, "session", "sessions")];
  const [, , fail, info] = meta.kinds;
  if (fail > 0) parts.push(`${n(fail)} failed`);
  if (info > 0) parts.push(`${n(info)} unknown outcome`);
  parts.push(markers === 0 ? "no anomaly to mark" : `${plural(markers, "anomaly transaction", "anomaly transactions")} marked`);
  return parts.join(", ");
}

/** Rank of session `id` among the ascending `ids` (the nearest rank if absent). */
export function rankOf(ids: Uint32Array, id: number): number {
  let lo = 0;
  let hi = ids.length;
  while (lo < hi) {
    const mid = (lo + hi) >>> 1;
    if ((ids[mid] ?? 0) < id) lo = mid + 1;
    else hi = mid;
  }
  return Math.min(lo, Math.max(0, ids.length - 1));
}

export interface LaneLabel {
  text: string;
  /** Vertical centre as a share of the lanes' height. */
  y: number;
}

/**
 * Gutter labels: one per lane when every lane is a session and tall enough
 * to read, otherwise the session count (and the row count when sessions
 * share rows) centred on the lanes.
 */
export function laneLabels(keys: number, lanes: number, ids: Uint32Array, laneH: number): LaneLabel[] {
  if (keys === lanes && laneH >= 13) {
    return Array.from({ length: lanes }, (_, i) => ({ text: `session ${ids[i] ?? i}`, y: (i + 0.5) / lanes }));
  }
  if (keys === lanes) return [{ text: plural(keys, "session", "sessions"), y: 0.5 }];
  return [
    { text: plural(keys, "session", "sessions"), y: 0.3 },
    { text: `in ${n(lanes)} rows`, y: 0.75 },
  ];
}

/** "session 4" for a lane of one key, "4 to 9" for a lane of grouped keys (the gutter is narrow). */
export function laneName(lane: number, keys: number, lanes: number, ids: Uint32Array, noun: string): string {
  const [a, b] = laneRange(lane, keys, lanes);
  const first = ids[a] ?? a;
  const last = ids[b] ?? b;
  return a === b ? `${noun} ${first}` : `${first} to ${last}`;
}
