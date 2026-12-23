/**
 * Canvas rendering of the detailed timeline from a computed layout. Three
 * bar styles, told apart by more than colour: the selected edge's two
 * transactions (filled accent, labelled), the anomaly's other transactions
 * (outlined, labelled) and the rest of the window (light, unlabelled).
 */
import type { Grid } from "../overview/aggregate";
import { drawAxis, drawGrid, readGridPalette } from "../overview/draw";
import { GUTTER, RIGHT_PAD } from "../overview/model";
import { laneName } from "../overview/labels";
import { txnName } from "./narrate";
import type { Bar, LaneMode, TimelineLayout } from "./timeline";

export interface Palette {
  ink: string;
  ink2: string;
  line: string;
  lineStrong: string;
  bar: string;
  barDim: string;
  other: string;
  mark: string;
  surface: string;
}

export function readPalette(el: Element): Palette {
  const css = getComputedStyle(el);
  const v = (name: string, fallback: string): string => css.getPropertyValue(name).trim() || fallback;
  return {
    ink: v("--ink-1", "#191919"),
    ink2: v("--ink-2", "#555555"),
    line: v("--line", "#d6d6d2"),
    lineStrong: v("--line-strong", "#a8a8a4"),
    bar: v("--accent", "#1b64be"),
    barDim: v("--surface-3", "#e5e5e1"),
    other: v("--surface-2", "#f0f0ed"),
    mark: v("--edge-rw", "#e35f1b"),
    surface: v("--surface-1", "#ffffff"),
  };
}

const FONT = "12px 'Inter Variable', system-ui, sans-serif";

function laneLines(ctx: CanvasRenderingContext2D, layout: TimelineLayout, p: Palette, w: number): void {
  ctx.font = FONT;
  ctx.textBaseline = "middle";
  for (const lane of layout.lanes) {
    ctx.fillStyle = p.ink2;
    ctx.fillText(lane.label, 4, lane.y + lane.h / 2);
    ctx.strokeStyle = p.line;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.moveTo(GUTTER - 4, Math.round(lane.y + lane.h) + 0.5);
    ctx.lineTo(w - 4, Math.round(lane.y + lane.h) + 0.5);
    ctx.stroke();
  }
}

function ticks(ctx: CanvasRenderingContext2D, layout: TimelineLayout, p: Palette, w: number, axisY: number): void {
  const box = { x: GUTTER, y: 0, w: w - GUTTER - RIGHT_PAD, h: axisY };
  drawAxis(ctx, layout.ticks, axisY + 11, box, p);
}

function bar(ctx: CanvasRenderingContext2D, b: Bar, on: boolean, p: Palette): void {
  const width = Math.max(3, b.x1 - b.x0);
  const inAnomaly = b.txn !== null;
  ctx.fillStyle = on ? p.bar : inAnomaly ? p.barDim : p.other;
  ctx.beginPath();
  ctx.roundRect(b.x0, b.y, width, b.h, 4);
  ctx.fill();
  if (!on) {
    ctx.strokeStyle = inAnomaly ? p.ink2 : p.lineStrong;
    ctx.lineWidth = inAnomaly ? 1.5 : 1;
    ctx.stroke();
  }
  if (b.open) {
    // Unknown completion: a dashed outline marks the open end.
    ctx.setLineDash([4, 3]);
    ctx.strokeStyle = p.ink2;
    ctx.lineWidth = 1;
    ctx.strokeRect(b.x1 - 12, b.y, 12, b.h);
    ctx.setLineDash([]);
  }
  if (b.txn === null) return;
  ctx.fillStyle = on ? p.surface : p.ink;
  const label = `${txnName(b.txn)}${b.outcome !== null && b.outcome !== "ok" ? ` ${b.outcome}` : ""}`;
  if (width > 36) ctx.fillText(label, b.x0 + 6, b.y + b.h / 2);
  else ctx.fillText(label, b.x1 + 4, b.y + b.h / 2);
}

function marks(ctx: CanvasRenderingContext2D, layout: TimelineLayout, p: Palette): void {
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

export function drawBars(ctx: CanvasRenderingContext2D, layout: TimelineLayout, involved: ReadonlySet<number>, p: Palette, w: number): void {
  laneLines(ctx, layout, p, w);
  const last = layout.lanes.at(-1);
  ticks(ctx, layout, p, w, last === undefined ? 0 : last.y + last.h);
  // Unrelated transactions first, so the anomaly's bars stay on top.
  const sorted = [...layout.bars].sort((a, b) => (a.txn === null ? 0 : 1) - (b.txn === null ? 0 : 1));
  for (const b of sorted) bar(ctx, b, b.txn !== null && involved.has(b.txn), p);
  marks(ctx, layout, p);
}

export interface GridView {
  grid: Grid;
  mode: LaneMode;
  ids: Uint32Array;
  /** Time axis of the same window, from a layout without bars. */
  layout: TimelineLayout;
  /** Anomaly transactions to mark: x position and name. */
  witness: readonly { x: number; txn: number }[];
}

/** The window aggregated per pixel column, with the anomaly's transactions marked on top. */
export function drawBinned(ctx: CanvasRenderingContext2D, v: GridView, canvas: HTMLCanvasElement, w: number, h: number, axis: number): void {
  const p = readPalette(canvas);
  const gp = readGridPalette(canvas);
  const room = h - axis;
  const box = { x: GUTTER, y: 0, w: Math.max(1, w - GUTTER - RIGHT_PAD), h: room };
  drawGrid(ctx, v.grid, box, gp);
  ctx.font = FONT;
  ctx.textBaseline = "middle";
  ctx.fillStyle = p.ink2;
  const laneH = room / v.grid.lanes;
  const step = Math.max(1, Math.ceil(14 / laneH));
  for (let lane = 0; lane < v.grid.lanes; lane += step) {
    ctx.fillText(laneName(lane, v.grid.keys, v.grid.lanes, v.ids, v.mode), 4, (lane + 0.5) * laneH);
  }
  ticks(ctx, v.layout, p, w, room);
  ctx.fillStyle = p.mark;
  for (const m of v.witness) {
    ctx.beginPath();
    ctx.moveTo(m.x - 5, 0);
    ctx.lineTo(m.x + 5, 0);
    ctx.lineTo(m.x, 8);
    ctx.closePath();
    ctx.fill();
  }
}
