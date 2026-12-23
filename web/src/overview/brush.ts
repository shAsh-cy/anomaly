/**
 * Brush logic of the overview strip: a time window inside the history's
 * domain, moved and resized by pointer or keyboard. Pure functions over
 * times in nanoseconds; the component converts pixels.
 */
import { formatNanos } from "../lib/format";

export interface Span {
  lo: number;
  hi: number;
}

/** Smallest window width as a share of the domain. */
export const MIN_SHARE = 0.002;
/** Keyboard step as a share of the window width. */
export const KEY_STEP = 0.1;

function minWidth(domain: Span): number {
  return Math.max((domain.hi - domain.lo) * MIN_SHARE, Number.MIN_VALUE);
}

/** Keep a span inside the domain and at least the minimum width. */
export function clampSpan(s: Span, domain: Span): Span {
  const full = domain.hi - domain.lo;
  const width = Math.min(full, Math.max(minWidth(domain), s.hi - s.lo));
  const lo = Math.min(domain.hi - width, Math.max(domain.lo, s.lo));
  return { lo, hi: lo + width };
}

/** Move the window by `dt`, keeping its width. */
export function moveBy(s: Span, dt: number, domain: Span): Span {
  return clampSpan({ lo: s.lo + dt, hi: s.hi + dt }, domain);
}

/** Move one edge by `dt`; the other edge stays. */
export function resizeEdge(s: Span, edge: "lo" | "hi", dt: number, domain: Span): Span {
  const m = minWidth(domain);
  if (edge === "hi") return { lo: s.lo, hi: Math.min(domain.hi, Math.max(s.lo + m, s.hi + dt)) };
  return { lo: Math.max(domain.lo, Math.min(s.hi - m, s.lo + dt)), hi: s.hi };
}

/** The window between two pointer positions, in either order. */
export function spanBetween(a: number, b: number, domain: Span): Span {
  const lo = Math.min(a, b);
  const hi = Math.max(a, b);
  const m = minWidth(domain);
  return clampSpan(hi - lo < m ? { lo: (lo + hi) / 2 - m / 2, hi: (lo + hi) / 2 + m / 2 } : { lo, hi }, domain);
}

/** The default window: the focus range with half its width on each side, or the whole domain. */
export function defaultSpan(domain: Span, focus: Span | null): Span {
  if (focus === null) return { ...domain };
  const w = Math.max(focus.hi - focus.lo, minWidth(domain));
  return clampSpan({ lo: focus.lo - w / 2, hi: focus.hi + w / 2 }, domain);
}

/** What a pointer press at `x` grabs, given the brush edges in pixels. */
export type Grab = "lo" | "hi" | "move" | "new";

/**
 * `full` is the plot width: a window over nearly all of it cannot move, so
 * a press inside it starts a new window instead.
 */
export function grabAt(x: number, x0: number, x1: number, full: number, handle = 8): Grab {
  if (Math.abs(x - x0) <= handle && x <= (x0 + x1) / 2) return "lo";
  if (Math.abs(x - x1) <= handle) return "hi";
  if (x > x0 && x < x1 && x1 - x0 < full * 0.98) return "move";
  return "new";
}

/** The window after a key press, or null when the key does nothing. */
export function keySpan(key: string, shift: boolean, s: Span, domain: Span): Span | null {
  const step = Math.max((s.hi - s.lo) * KEY_STEP, minWidth(domain));
  switch (key) {
    case "ArrowLeft":
    case "ArrowDown":
      return shift ? resizeEdge(s, "hi", -step, domain) : moveBy(s, -step, domain);
    case "ArrowRight":
    case "ArrowUp":
      return shift ? resizeEdge(s, "hi", step, domain) : moveBy(s, step, domain);
    case "PageDown":
      return moveBy(s, -(s.hi - s.lo), domain);
    case "PageUp":
      return moveBy(s, s.hi - s.lo, domain);
    case "Home":
      return moveBy(s, domain.lo - s.lo, domain);
    case "End":
      return moveBy(s, domain.hi - s.hi, domain);
    default:
      return null;
  }
}

/** Offset label relative to the history start. */
export function offset(t: number, origin: number): string {
  const d = Math.max(0, t - origin);
  return d === 0 ? "0" : `+${formatNanos(Math.round(d))}`;
}

/** Text for assistive technology: where the window is and how wide. */
export function valueText(s: Span, domain: Span): string {
  return `from ${offset(s.lo, domain.lo)} to ${offset(s.hi, domain.lo)} of ${formatNanos(Math.round(domain.hi - domain.lo))}`;
}

/** Position of the window's middle as a percentage of the domain. */
export function percent(s: Span, domain: Span): number {
  const full = domain.hi - domain.lo;
  return full <= 0 ? 0 : Math.round((((s.lo + s.hi) / 2 - domain.lo) / full) * 100);
}
