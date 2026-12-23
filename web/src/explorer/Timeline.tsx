/**
 * Canvas timeline: one lane per process or session, invoke-to-completion
 * bars, and tick marks for the operations the selected edge's proof cites.
 * With a history model it draws the transactions in the window brushed on
 * the overview strip (aggregated per pixel column when the window holds
 * more than the cap); without one, or until the history is indexed, the
 * anomaly's transactions. A visually hidden list mirrors the canvas for
 * screen readers.
 */
import { createEffect, createMemo, createSignal, For, type JSX, onCleanup, onMount, Show } from "solid-js";
import type { Op, TxnRef, WitnessEdge } from "../gen/types";
import { theme } from "../app/theme";
import { formatNanos } from "../lib/format";
import { Chip } from "../components/Chip";
import { offset } from "../overview/brush";
import { GUTTER, type HistoryModel, MAX_BARS, RIGHT_PAD } from "../overview/model";
import type { WindowTxns } from "../overview/aggregate";
import { barsFrom, hitBar, type LaneMode, layoutTimeline, marksFrom, type TimelineBarInput } from "./timeline";
import { drawBars, drawBinned, readPalette } from "./timelineDraw";
import { txnName } from "./narrate";

export interface TimelineProps {
  txns: readonly TxnRef[];
  ops: ReadonlyMap<number, Op>;
  edge: WitnessEdge | undefined;
  /** The whole history, when the overview strip is shown. */
  model?: HistoryModel;
}

const AXIS = 22;
const MIN_LANE = 12;
const OUTCOMES: readonly (Op["type"] | null)[] = [null, "ok", "fail", "info"];

/** Window transactions as bar inputs; the anomaly's are named. Bounded by `MAX_BARS`. */
export function windowBars(w: WindowTxns, byInvoke: ReadonlyMap<number, number>): TimelineBarInput[] {
  return Array.from({ length: w.n }, (_, i) => {
    const end = w.end[i] ?? NaN;
    const id = w.invoke[i] ?? 0;
    return {
      id,
      txn: byInvoke.get(id) ?? null,
      process: w.process[i] ?? 0,
      session: w.session[i] ?? 0,
      start: w.start[i] ?? 0,
      end: Number.isNaN(end) ? null : end,
      outcome: OUTCOMES[w.outcome[i] ?? 0] ?? null,
    };
  });
}

export function Timeline(props: TimelineProps): JSX.Element {
  let canvas: HTMLCanvasElement | undefined;
  let box: HTMLDivElement | undefined;
  const [size, setSize] = createSignal({ w: 600, h: 140 });
  const [mode, setMode] = createSignal<LaneMode>("process");
  const [hover, setHover] = createSignal<{ x: number; y: number; text: string } | null>(null);

  const byInvoke = createMemo(() => new Map(props.txns.map((t) => [t.invoke, t.txn])));
  const win = createMemo(() => props.model?.window() ?? null);
  const origin = createMemo(() => props.model?.domain()?.lo);
  const bars = createMemo(() => {
    const w = win();
    return w?.txns != null ? windowBars(w.txns, byInvoke()) : barsFrom(props.txns, props.ops);
  });
  const layout = createMemo(() => {
    const w = win();
    return layoutTimeline(w?.grid != null ? [] : bars(), marksFrom(props.edge?.proof.ops ?? [], props.txns, props.ops), {
      width: size().w,
      height: size().h,
      laneMode: mode(),
      domain: w === null ? undefined : [w.t0, w.t1],
      origin: origin(),
      axis: AXIS,
      gutter: GUTTER,
      minLane: MIN_LANE,
    });
  });
  const involved = createMemo(() => new Set(props.edge === undefined ? [] : [props.edge.from, props.edge.to]));

  onMount(() => {
    if (box === undefined || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      const r = entries[0]?.contentRect;
      if (r !== undefined && r.width > 0 && r.height > 0) setSize({ w: Math.floor(r.width), h: Math.floor(r.height) });
    });
    ro.observe(box);
    onCleanup(() => {
      ro.disconnect();
    });
  });

  createEffect(() => {
    const { w, h } = size();
    props.model?.setDetail({ bins: Math.max(1, w - GUTTER - RIGHT_PAD), maxLanes: Math.floor((h - AXIS) / MIN_LANE), by: mode() });
  });

  createEffect(() => {
    const l = layout();
    const inv = involved();
    const w = win();
    theme();
    const { w: cw, h } = size();
    if (canvas === undefined) return;
    const ctx = canvas.getContext("2d");
    if (ctx === null) return;
    const dpr = typeof devicePixelRatio === "number" ? devicePixelRatio : 1;
    canvas.width = Math.round(cw * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, cw, h);
    const meta = props.model?.state();
    if (w?.grid != null && meta?.kind === "ready") {
      const ids = mode() === "process" ? meta.meta.processIds : meta.meta.sessionIds;
      const x = (t: number): number => GUTTER + ((t - w.t0) / (w.t1 - w.t0)) * (cw - GUTTER - RIGHT_PAD);
      const marks = witness().flatMap((b) =>
        b.start !== null && b.txn !== null && b.start >= w.t0 && b.start <= w.t1 ? [{ x: x(b.start), txn: b.txn }] : [],
      );
      drawBinned(ctx, { grid: w.grid, mode: mode(), ids, layout: l, witness: marks }, canvas, cw, h, AXIS);
      return;
    }
    drawBars(ctx, l, inv, readPalette(canvas), cw);
  });

  const witness = createMemo(() => barsFrom(props.txns, props.ops));
  const describe = (id: number): string => {
    const b = bars().find((x) => x.id === id) ?? witness().find((x) => x.id === id);
    if (b === undefined) return "transaction";
    const name = b.txn === null ? `Transaction invoked at operation ${b.id}` : txnName(b.txn);
    const lane = `process ${b.process}, session ${b.session}`;
    const at = (t: number): string => (origin() === undefined ? formatNanos(t) : offset(t, origin() ?? 0));
    const start = b.start === null ? "unknown" : at(b.start);
    const end = b.end === null ? "no completion recorded" : `${b.outcome ?? "done"} at ${at(b.end)}`;
    return `${name} on ${lane}: invoked at ${start}, ${end}`;
  };

  const caption = (): string => {
    const w = win();
    if (w === null) return "the anomaly's transactions, invoke to completion";
    const range = `${offset(w.t0, origin() ?? w.t0)} to ${offset(w.t1, origin() ?? w.t0)}`;
    return w.txns !== null
      ? `${range}: ${w.txns.n.toLocaleString("en-US")} transactions`
      : `${range}: over ${MAX_BARS.toLocaleString("en-US")} transactions, shown as operations per column; narrow the window to see each one`;
  };

  return (
    <section
      class="timeline"
      aria-labelledby="timeline-title"
      data-window-ms={win()?.ms}
      data-window={win() === null ? "none" : win()?.txns != null ? "transactions" : "aggregated"}
    >
      <header class="panel-head">
        <h2 id="timeline-title" class="panel-title">
          Timeline
        </h2>
        <span class="muted small timeline-caption" aria-live="polite">
          {caption()}
        </span>
        <div class="panel-actions" role="group" aria-label="Lanes">
          <Chip pressed={mode() === "process"} onClick={() => setMode("process")}>
            by process
          </Chip>
          <Chip pressed={mode() === "session"} onClick={() => setMode("session")}>
            by session
          </Chip>
        </div>
      </header>
      <div
        class="timeline-canvas"
        ref={box}
        onMouseMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          const bar = win()?.grid != null ? null : hitBar(layout(), e.clientX - r.left, e.clientY - r.top);
          setHover(bar === null ? null : { x: e.clientX - r.left, y: e.clientY - r.top, text: describe(bar.id) });
        }}
        onMouseLeave={() => setHover(null)}
      >
        <canvas
          ref={canvas}
          role="img"
          aria-label={`Timeline of ${win() === null ? props.txns.length : (win()?.txns?.n ?? "many")} transactions${
            win() === null ? "" : " in the window"
          }; highlighted: ${props.edge === undefined ? "none" : `${txnName(props.edge.from)} and ${txnName(props.edge.to)}`}`}
        />
        <Show when={hover()}>
          {(h) => (
            <div class="chart-tip" style={{ left: `${h().x + 12}px`, top: `${h().y + 12}px` }}>
              {h().text}
            </div>
          )}
        </Show>
      </div>
      <ul class="sr-only">
        <For each={props.txns}>{(t) => <li>{describe(t.invoke)}</li>}</For>
      </ul>
    </section>
  );
}
