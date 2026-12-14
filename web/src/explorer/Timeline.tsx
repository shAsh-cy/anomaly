/**
 * Canvas timeline of the cycle's transactions: one lane per process or
 * session, invoke-to-completion bars, and tick marks for the operations the
 * selected edge's proof cites. A visually hidden list mirrors the canvas
 * for screen readers.
 */
import { createEffect, createMemo, createSignal, For, type JSX, onCleanup, onMount, Show } from "solid-js";
import type { Op, TxnRef, WitnessEdge } from "../gen/types";
import { theme } from "../app/theme";
import { formatNanos } from "../lib/format";
import { Chip } from "../components/Chip";
import { barsFrom, hitBar, type LaneMode, layoutTimeline, marksFrom, type TimelineLayout } from "./timeline";
import { txnName } from "./narrate";

export interface TimelineProps {
  txns: readonly TxnRef[];
  ops: ReadonlyMap<number, Op>;
  edge: WitnessEdge | undefined;
}

interface Palette {
  ink: string;
  ink2: string;
  line: string;
  bar: string;
  barDim: string;
  focus: string;
  mark: string;
  surface: string;
}

function readPalette(el: Element): Palette {
  const css = getComputedStyle(el);
  const v = (name: string, fallback: string): string => css.getPropertyValue(name).trim() || fallback;
  return {
    ink: v("--ink-1", "#191919"),
    ink2: v("--ink-2", "#555555"),
    line: v("--line", "#d6d6d2"),
    bar: v("--accent", "#1b64be"),
    barDim: v("--surface-3", "#e5e5e1"),
    focus: v("--focus", "#1b64be"),
    mark: v("--edge-rw", "#e35f1b"),
    surface: v("--surface-1", "#ffffff"),
  };
}

function draw(ctx: CanvasRenderingContext2D, layout: TimelineLayout, involved: ReadonlySet<number>, p: Palette, w: number, h: number): void {
  ctx.clearRect(0, 0, w, h);
  ctx.font = "12px 'Inter Variable', system-ui, sans-serif";
  ctx.textBaseline = "middle";
  for (const lane of layout.lanes) {
    ctx.fillStyle = p.ink2;
    ctx.fillText(lane.label, 4, lane.y + lane.h / 2);
    ctx.strokeStyle = p.line;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(84, Math.round(lane.y + lane.h) + 0.5);
    ctx.lineTo(w - 4, Math.round(lane.y + lane.h) + 0.5);
    ctx.stroke();
  }
  const axisY = layout.lanes.length === 0 ? 0 : (layout.lanes.at(-1)?.y ?? 0) + (layout.lanes.at(-1)?.h ?? 0);
  ctx.fillStyle = p.ink2;
  ctx.textAlign = "center";
  for (const t of layout.ticks) {
    ctx.fillText(t.label, Math.min(w - 30, Math.max(110, t.x)), axisY + 11);
  }
  ctx.textAlign = "left";
  for (const b of layout.bars) {
    const on = involved.has(b.txn);
    ctx.fillStyle = on ? p.bar : p.barDim;
    const width = Math.max(3, b.x1 - b.x0);
    ctx.beginPath();
    ctx.roundRect(b.x0, b.y, width, b.h, 4);
    ctx.fill();
    if (b.open) {
      // Unknown completion: a dashed outline marks the open end.
      ctx.setLineDash([4, 3]);
      ctx.strokeStyle = p.ink2;
      ctx.strokeRect(b.x1 - 12, b.y, 12, b.h);
      ctx.setLineDash([]);
    }
    ctx.fillStyle = on ? p.surface : p.ink;
    const label = `${txnName(b.txn)}${b.outcome !== null && b.outcome !== "ok" ? ` ${b.outcome}` : ""}`;
    if (width > 36) ctx.fillText(label, b.x0 + 6, b.y + b.h / 2);
    else ctx.fillText(label, b.x1 + 4, b.y + b.h / 2);
  }
  for (const m of layout.marks) {
    ctx.strokeStyle = p.mark;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.moveTo(m.x, m.y0);
    ctx.lineTo(m.x, m.y1);
    ctx.stroke();
    ctx.fillStyle = p.mark;
    ctx.beginPath();
    ctx.moveTo(m.x - 5, m.y0);
    ctx.lineTo(m.x + 5, m.y0);
    ctx.lineTo(m.x, m.y0 + 6);
    ctx.closePath();
    ctx.fill();
  }
}

export function Timeline(props: TimelineProps): JSX.Element {
  let canvas: HTMLCanvasElement | undefined;
  let box: HTMLDivElement | undefined;
  const [size, setSize] = createSignal({ w: 600, h: 140 });
  const [mode, setMode] = createSignal<LaneMode>("process");
  const [hover, setHover] = createSignal<{ x: number; y: number; text: string } | null>(null);

  const bars = createMemo(() => barsFrom(props.txns, props.ops));
  const layout = createMemo(() =>
    layoutTimeline(bars(), marksFrom(props.edge?.proof.ops ?? [], props.txns, props.ops), {
      width: size().w,
      height: size().h,
      laneMode: mode(),
    }),
  );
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
    const l = layout();
    const inv = involved();
    theme();
    const { w, h } = size();
    if (canvas === undefined) return;
    const ctx = canvas.getContext("2d");
    if (ctx === null) return;
    const dpr = typeof devicePixelRatio === "number" ? devicePixelRatio : 1;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    draw(ctx, l, inv, readPalette(canvas), w, h);
  });

  const describe = (txn: number): string => {
    const b = bars().find((x) => x.txn === txn);
    if (b === undefined) return txnName(txn);
    const lane = mode() === "process" ? `process ${b.process}` : `session ${b.session}`;
    const start = b.start === null ? "unknown" : formatNanos(b.start);
    const end = b.end === null ? "no completion recorded" : `${b.outcome ?? "done"} at ${formatNanos(b.end)}`;
    return `${txnName(txn)} on ${lane}: invoked at ${start}, ${end}`;
  };

  return (
    <section class="timeline" aria-labelledby="timeline-title">
      <header class="panel-head">
        <h2 id="timeline-title" class="panel-title">
          Timeline
        </h2>
        <span class="muted small">invoke to completion, client time</span>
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
          const bar = hitBar(layout(), e.clientX - r.left, e.clientY - r.top);
          setHover(bar === null ? null : { x: e.clientX - r.left, y: e.clientY - r.top, text: describe(bar.txn) });
        }}
        onMouseLeave={() => setHover(null)}
      >
        <canvas
          ref={canvas}
          role="img"
          aria-label={`Timeline of ${props.txns.length} transactions; highlighted: ${
            props.edge === undefined ? "none" : `${txnName(props.edge.from)} and ${txnName(props.edge.to)}`
          }`}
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
        <For each={props.txns}>{(t) => <li>{describe(t.txn)}</li>}</For>
      </ul>
    </section>
  );
}
