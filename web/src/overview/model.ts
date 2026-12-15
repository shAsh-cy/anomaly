/**
 * State shared by the overview strip and the detailed timeline: the loaded
 * history, the overview grid (requested again only when the strip is
 * resized), the brushed window and the window's contents. Requests go to
 * the timeline worker; this module only keeps their answers.
 */
import { type Accessor, createEffect, createMemo, createSignal, on } from "solid-js";
import type { Grid, GridRequest } from "./aggregate";
import { clampSpan, defaultSpan, type Span } from "./brush";
import { type LoadOutcome, sharedTimeline, type TimelineClient } from "./client";
import type { HistoryMeta, LoadFailure, WindowReply } from "./protocol";

/** Left gutter for lane labels and right padding, shared with the detailed timeline. */
export const GUTTER = 100;
export const RIGHT_PAD = 8;
/** Transactions drawn one by one in the detailed timeline before it aggregates. */
export const MAX_BARS = 1500;

export type HistoryState =
  | { kind: "idle" }
  | { kind: "loading" }
  | { kind: "failed"; reason: LoadFailure | "no-worker" }
  | { kind: "ready"; load: number; meta: HistoryMeta };

export type DetailShape = Omit<GridRequest, "t0" | "t1">;

export interface HistoryModel {
  state: Accessor<HistoryState>;
  domain: Accessor<Span | null>;
  span: Accessor<Span | null>;
  setSpan: (s: Span) => void;
  grid: Accessor<{ grid: Grid; ms: number } | null>;
  setStrip: (shape: { bins: number; maxLanes: number }) => void;
  window: Accessor<WindowReply | null>;
  setDetail: (shape: DetailShape) => void;
}

export function domainOf(meta: HistoryMeta): Span | null {
  if (meta.ops === 0) return null;
  return { lo: meta.t0, hi: Math.max(meta.t1, meta.t0 + 1) };
}

function sameShape<T extends object>(a: T | null, b: T): boolean {
  return a !== null && Object.entries(b).every(([k, v]) => (a as Record<string, unknown>)[k] === v);
}

export function createHistoryModel(
  source: Accessor<Blob | string | null>,
  focus: Accessor<Span | null>,
  client: () => TimelineClient = sharedTimeline,
): HistoryModel {
  const [state, setState] = createSignal<HistoryState>({ kind: "idle" });
  const [span, setSpanRaw] = createSignal<Span | null>(null);
  const [strip, setStripRaw] = createSignal<{ bins: number; maxLanes: number } | null>(null);
  const [detail, setDetailRaw] = createSignal<DetailShape | null>(null);
  const [grid, setGrid] = createSignal<{ grid: Grid; ms: number } | null>(null);
  const [win, setWin] = createSignal<WindowReply | null>(null);

  createEffect(
    on(source, (src) => {
      setGrid(null);
      setWin(null);
      if (src === null) {
        setState({ kind: "idle" });
        return;
      }
      setState({ kind: "loading" });
      void client()
        .load(src)
        .then((r: LoadOutcome) => {
          if (source() !== src) return;
          setState(r.ok ? { kind: "ready", load: r.load, meta: r.meta } : { kind: "failed", reason: r.reason });
        });
    }),
  );

  const ready = createMemo(() => {
    const s = state();
    return s.kind === "ready" ? s : null;
  });
  const domain = createMemo(() => {
    const r = ready();
    return r === null ? null : domainOf(r.meta);
  });

  // A new history or a new anomaly resets the window to the anomaly.
  createEffect(
    on([domain, focus], ([d, f]) => {
      setSpanRaw(d === null ? null : defaultSpan(d, f === null ? null : clampSpan(f, d)));
    }),
  );

  createEffect(
    on([ready, domain, strip], ([r, d, shape]) => {
      if (r === null || d === null || shape === null) return;
      void client()
        .grid(r.load, { t0: d.lo, t1: d.hi, bins: shape.bins, maxLanes: shape.maxLanes, by: "session" })
        .then((g) => {
          if (g !== null && ready() === r) setGrid(g);
        });
    }),
  );

  createEffect(
    on([ready, span, detail], ([r, s, shape]) => {
      if (r === null || s === null || shape === null) return;
      void client()
        .window(r.load, { t0: s.lo, t1: s.hi, maxBars: MAX_BARS, grid: shape })
        .then((w) => {
          if (w !== null && ready() === r) setWin(w);
        });
    }),
  );

  return {
    state,
    domain,
    span,
    setSpan: (s) => {
      const d = domain();
      if (d !== null) setSpanRaw(clampSpan(s, d));
    },
    grid,
    setStrip: (shape) => {
      if (!sameShape(strip(), shape)) setStripRaw(shape);
    },
    window: win,
    setDetail: (shape) => {
      if (!sameShape(detail(), shape)) setDetailRaw(shape);
    },
  };
}
