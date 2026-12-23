/**
 * Whole-history overview strip: one lane per session (grouped into rows
 * when there are more sessions than room), operations aggregated per pixel
 * column by the timeline worker, anomaly transactions marked, and a brush
 * that sets the detailed timeline's window. Brushing moves a DOM element;
 * the canvas is redrawn only when the grid, size, theme or markers change.
 */
import { createEffect, createMemo, createSignal, For, type JSX, Match, onCleanup, onMount, Show, Switch } from "solid-js";
import { theme } from "../app/theme";
import { laneOf } from "./aggregate";
import { defaultSpan, type Grab, grabAt, keySpan, moveBy, offset, percent, resizeEdge, type Span, spanBetween, valueText } from "./brush";
import { axisTicks } from "./axis";
import { type Box, drawAxis, drawGrid, readGridPalette } from "./draw";
import { GUTTER, type HistoryModel, RIGHT_PAD } from "./model";
import { laneLabels, type Marker, rankOf, summary } from "./labels";
import { Tooltip } from "../components/Tooltip";

export const KEY_TEXT =
  "Each lane is a session, or a row of sessions. Bar height: operations in that slice of time. A tick on a lane's top edge: a failed operation; on its bottom edge: an operation whose outcome is unknown. Triangle: a transaction of the anomaly. The framed window is shown in the timeline below.";

export interface OverviewProps {
  model: HistoryModel;
  markers: readonly Marker[];
  /** Window the anomaly occupies, for "Back to the anomaly"; null when there is none. */
  focus: Span | null;
}

/** Marker row above the lanes and axis row below them, in CSS pixels. */
const MARK_H = 14;
const AXIS_H = 16;
/** Thinnest lane before sessions are grouped into rows. */
const MIN_LANE = 3;

interface Size {
  w: number;
  h: number;
}

function lanesBox(s: Size): Box {
  return { x: GUTTER, y: MARK_H, w: Math.max(1, s.w - GUTTER - RIGHT_PAD), h: Math.max(1, s.h - MARK_H - AXIS_H) };
}

function draw(canvas: HTMLCanvasElement, props: OverviewProps, size: Size): void {
  const ctx = canvas.getContext("2d");
  const g = props.model.grid()?.grid;
  const d = props.model.domain();
  const st = props.model.state();
  if (ctx === null || g === undefined || d === null || st.kind !== "ready") return;
  const dpr = typeof devicePixelRatio === "number" ? devicePixelRatio : 1;
  canvas.width = Math.round(size.w * dpr);
  canvas.height = Math.round(size.h * dpr);
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, size.w, size.h);
  const p = readGridPalette(canvas);
  const box = lanesBox(size);
  drawGrid(ctx, g, box, p);
  drawAxis(ctx, axisTicks(d.lo, d.hi, d.lo, box.x, box.w), box.y + box.h + AXIS_H / 2 + 1, box, p);
  ctx.fillStyle = p.ink2;
  ctx.textBaseline = "middle";
  const laneH = box.h / g.lanes;
  for (const l of laneLabels(g.keys, g.lanes, st.meta.sessionIds, laneH)) {
    ctx.fillText(l.text, 4, box.y + l.y * box.h);
  }
  // Anomaly markers: a triangle in the marker row and a line through the session's lane.
  ctx.fillStyle = p.mark;
  ctx.strokeStyle = p.mark;
  ctx.lineWidth = 2;
  let first = Infinity;
  for (const m of props.markers) {
    const x = box.x + ((m.time - d.lo) / (d.hi - d.lo)) * box.w;
    first = Math.min(first, x);
    const lane = laneOf(rankOf(st.meta.sessionIds, m.session), g.keys, g.lanes);
    ctx.beginPath();
    ctx.moveTo(x - 5, 1);
    ctx.lineTo(x + 5, 1);
    ctx.lineTo(x, MARK_H - 3);
    ctx.closePath();
    ctx.fill();
    ctx.beginPath();
    ctx.moveTo(x, box.y + lane * laneH);
    ctx.lineTo(x, box.y + (lane + 1) * laneH);
    ctx.stroke();
  }
  if (first < Infinity) {
    ctx.fillStyle = p.ink;
    ctx.font = "600 12px 'Inter Variable', system-ui, sans-serif";
    const label = "anomaly";
    const w = ctx.measureText(label).width;
    const right = first + 8 + w <= box.x + box.w;
    ctx.textAlign = right ? "left" : "right";
    ctx.fillText(label, right ? first + 8 : first - 8, MARK_H / 2);
    ctx.textAlign = "left";
  }
}

export function Overview(props: OverviewProps): JSX.Element {
  let plot: HTMLDivElement | undefined;
  let canvas: HTMLCanvasElement | undefined;
  const [size, setSize] = createSignal<Size>({ w: 0, h: 0 });
  const m = props.model;
  const ready = createMemo(() => {
    const s = m.state();
    return s.kind === "ready" ? s : null;
  });

  onMount(() => {
    if (plot === undefined || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      const r = entries[0]?.contentRect;
      if (r !== undefined && r.width > 0 && r.height > 0) setSize({ w: Math.floor(r.width), h: Math.floor(r.height) });
    });
    ro.observe(plot);
    onCleanup(() => {
      ro.disconnect();
    });
  });

  createEffect(() => {
    const s = size();
    if (s.w === 0) return;
    const box = lanesBox(s);
    m.setStrip({ bins: Math.floor(box.w), maxLanes: Math.floor(box.h / MIN_LANE) });
  });

  createEffect(() => {
    theme();
    if (canvas !== undefined) draw(canvas, props, size());
  });

  // Brush position in pixels.
  const brushPx = createMemo(() => {
    const s = m.span();
    const d = m.domain();
    const box = lanesBox(size());
    if (s === null || d === null || size().w === 0) return null;
    const x = (t: number): number => box.x + ((t - d.lo) / (d.hi - d.lo)) * box.w;
    return { x0: x(s.lo), x1: Math.max(x(s.lo) + 2, x(s.hi)) };
  });

  // Pointer brushing, at most one window update per animation frame.
  let frame = false;
  let next: Span | null = null;
  let live = true;
  const schedule = (s: Span): void => {
    next = s;
    if (frame) return;
    frame = true;
    nextFrame(() => {
      frame = false;
      if (live && next !== null) m.setSpan(next);
    });
  };
  onCleanup(() => {
    live = false;
  });
  let drag: { grab: Grab; startT: number; start: Span } | null = null;
  const timeAt = (clientX: number): number | null => {
    const d = m.domain();
    if (plot === undefined || d === null) return null;
    const box = lanesBox(size());
    const x = clientX - plot.getBoundingClientRect().left;
    return d.lo + ((x - box.x) / box.w) * (d.hi - d.lo);
  };
  const onDown = (e: PointerEvent): void => {
    const t = timeAt(e.clientX);
    const s = m.span();
    const px = brushPx();
    if (t === null || s === null || px === null || plot === undefined || e.button !== 0) return;
    const grab = grabAt(e.clientX - plot.getBoundingClientRect().left, px.x0, px.x1, lanesBox(size()).w);
    drag = { grab, startT: t, start: s };
    capture(plot, e.pointerId, true);
    e.preventDefault();
    plot.querySelector<HTMLElement>(".overview-brush")?.focus({ preventScroll: true });
  };
  const onMove = (e: PointerEvent): void => {
    const d = m.domain();
    const t = timeAt(e.clientX);
    if (drag === null || d === null || t === null) return;
    const dt = t - drag.startT;
    if (drag.grab === "move") schedule(moveBy(drag.start, dt, d));
    else if (drag.grab === "new") schedule(spanBetween(drag.startT, t, d));
    else schedule(resizeEdge(drag.start, drag.grab, dt, d));
  };
  const onUp = (e: PointerEvent): void => {
    drag = null;
    if (plot !== undefined) capture(plot, e.pointerId, false);
  };
  const onKey = (e: KeyboardEvent): void => {
    const s = m.span();
    const d = m.domain();
    if (s === null || d === null) return;
    const out = keySpan(e.key, e.shiftKey, s, d);
    if (out === null) return;
    e.preventDefault();
    m.setSpan(out);
  };

  return (
    <section
      class="overview"
      aria-labelledby="overview-title"
      data-state={ready() === null ? m.state().kind : ready()?.meta.ops === 0 ? "empty" : "ready"}
      data-ops={ready()?.meta.ops}
      data-load-ms={ready()?.meta.loadMs}
      data-grid-ms={m.grid()?.ms}
    >
      <div class="overview-head">
        <h3 id="overview-title" class="overview-title">
          Whole history
        </h3>
        <Tooltip text={KEY_TEXT}>
          <span class="hint" tabIndex={0} aria-label="Key to the overview">
            ?
          </span>
        </Tooltip>
        <span class="muted small overview-caption">
          <Switch>
            <Match when={m.state().kind === "loading"}>Reading the history</Match>
            <Match when={(() => { const s = m.state(); return s.kind === "failed" ? s : null; })()}>
              {(s) =>
                s().reason === "not-jsonl"
                  ? "The overview reads Anomaly JSONL histories only"
                  : "The overview could not read this history"
              }
            </Match>
            <Match when={ready()}>{(r) => summary(r().meta, props.markers.length)}</Match>
          </Switch>
        </span>
        <Show when={ready() !== null && (ready()?.meta.ops ?? 0) > 0}>
          <div class="overview-actions">
            <button type="button" class="link-button small" onClick={() => { const d = m.domain(); if (d !== null) m.setSpan(d); }}>
              Show all
            </button>
            <Show when={props.focus}>
              {(f) => (
                <button type="button" class="link-button small" onClick={() => { const d = m.domain(); if (d !== null) m.setSpan(defaultSpan(d, f())); }}>
                  Back to the anomaly
                </button>
              )}
            </Show>
          </div>
        </Show>
      </div>
      <div
        class="overview-plot"
        classList={{ "is-pending": m.grid() === null }}
        ref={plot}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onUp}
      >
        <canvas ref={canvas} role="img" aria-label={canvasLabel(props, ready()?.meta.ops ?? 0)} />
        <Show when={ready() !== null && (ready()?.meta.ops ?? 0) === 0}>
          <p class="overview-empty small muted">This history has no operations.</p>
        </Show>
        <Show when={brushPx()}>
          {(px) => (
            <>
              <div class="overview-shade" style={{ left: `${GUTTER}px`, width: `${Math.max(0, px().x0 - GUTTER)}px` }} />
              <div class="overview-shade" style={{ left: `${px().x1}px`, right: `${RIGHT_PAD}px` }} />
              <div
                class="overview-brush"
                style={{ left: `${px().x0}px`, width: `${px().x1 - px().x0}px` }}
                tabIndex={0}
                role="slider"
                aria-label="Timeline window"
                aria-describedby="overview-keys"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={percent(m.span() ?? { lo: 0, hi: 0 }, m.domain() ?? { lo: 0, hi: 1 })}
                aria-valuetext={valueText(m.span() ?? { lo: 0, hi: 0 }, m.domain() ?? { lo: 0, hi: 1 })}
                onKeyDown={onKey}
              >
                <span class="overview-handle is-lo" aria-hidden="true" />
                <span class="overview-handle is-hi" aria-hidden="true" />
              </div>
            </>
          )}
        </Show>
      </div>
      <p id="overview-keys" class="sr-only">
        Drag to choose the window of the detailed timeline. Arrow keys move the window; Shift with an arrow key changes
        its width; Home and End jump to the start or end.
      </p>
      <Show when={ready() !== null && props.markers.length > 0}>
        <ul class="sr-only">
          <For each={props.markers}>
            {(mk) => (
              <li>
                Anomaly transaction {mk.label} at {offset(mk.time, m.domain()?.lo ?? 0)} on session {mk.session}
              </li>
            )}
          </For>
        </ul>
      </Show>
    </section>
  );
}

function nextFrame(cb: () => void): void {
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(cb);
  else setTimeout(cb, 16);
}

/** Pointer capture, where the environment has it. */
function capture(el: HTMLElement, pointer: number, on: boolean): void {
  if (typeof el.setPointerCapture !== "function") return;
  if (on) el.setPointerCapture(pointer);
  else if (el.hasPointerCapture(pointer)) el.releasePointerCapture(pointer);
}

function canvasLabel(props: OverviewProps, ops: number): string {
  const marks = props.markers.length === 0 ? "no anomaly marked" : `${props.markers.length} anomaly transactions marked`;
  return `Overview of ${ops.toLocaleString("en-US")} operations by session, one column per time slice; ${marks}`;
}
