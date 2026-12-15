/** Time axis ticks shared by the overview strip and the detailed timeline. */
import { offset } from "./brush";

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

export interface AxisTick {
  x: number;
  label: string;
}

/**
 * Ticks at round offsets from `origin` inside `[t0, t1]`, mapped onto the
 * pixel range starting at `x` with width `w`.
 */
export function axisTicks(t0: number, t1: number, origin: number, x: number, w: number, spacing = 110): AxisTick[] {
  if (t1 <= t0 || w <= 0) return [];
  const step = niceStep(t1 - t0, Math.max(2, Math.floor(w / spacing)));
  const first = origin + Math.max(0, Math.ceil((t0 - origin) / step)) * step;
  const out: AxisTick[] = [];
  for (let t = first; t <= t1 && out.length < 50; t += step) {
    out.push({ x: x + ((t - t0) / (t1 - t0)) * w, label: offset(t, origin) });
  }
  return out;
}
