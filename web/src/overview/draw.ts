/**
 * Canvas drawing of an aggregated grid: per lane and pixel column, a bar
 * whose height is the operation count (square-root scale), a tick on the
 * lane's top edge where an operation failed and one on its bottom edge
 * where an outcome is unknown (info). Position, not only colour, tells the
 * two apart. One path per colour keeps a redraw to three fills.
 */
import { CELL, type Grid } from "./aggregate";
import type { AxisTick } from "./axis";

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface GridPalette {
  ops: string;
  fail: string;
  info: string;
  line: string;
  ink2: string;
}

/** Height of the fail and info bands when a lane has room for them. */
const BAND = 2;

export function readGridPalette(el: Element): GridPalette & { mark: string; surface: string; ink: string } {
  const css = getComputedStyle(el);
  const v = (name: string, fallback: string): string => css.getPropertyValue(name).trim() || fallback;
  return {
    ops: v("--ink-3", "#6b6b6b"),
    fail: v("--bad", "#b42b2c"),
    info: v("--warn", "#8a5a00"),
    line: v("--line", "#d6d6d2"),
    ink2: v("--ink-2", "#555555"),
    ink: v("--ink-1", "#191919"),
    mark: v("--edge-rw", "#e35f1b"),
    surface: v("--surface-1", "#ffffff"),
  };
}

export function drawGrid(ctx: CanvasRenderingContext2D, g: Grid, box: Box, p: GridPalette): void {
  const laneH = box.h / g.lanes;
  const colW = box.w / g.bins;
  const bands = laneH >= 4 * BAND + 2;
  const band = bands ? BAND : 0;
  const room = Math.max(1, laneH - 2 * band - 1);
  const ops = new Path2D();
  const fail = new Path2D();
  const info = new Path2D();
  const scale = g.max > 0 ? 1 / Math.sqrt(g.max) : 0;
  for (let lane = 0; lane < g.lanes; lane++) {
    const top = box.y + lane * laneH;
    const bottom = top + laneH - 1;
    for (let b = 0; b < g.bins; b++) {
      const cell = (lane * g.bins + b) * CELL;
      const n = g.cells[cell] ?? 0;
      if (n === 0) continue;
      const x = box.x + b * colW;
      const w = Math.max(1, colW);
      const h = Math.max(1, room * Math.sqrt(n) * scale);
      ops.rect(x, bottom - band - h, w, h);
      if ((g.cells[cell + 2] ?? 0) > 0) fail.rect(x, top, w, Math.max(1, band));
      if ((g.cells[cell + 3] ?? 0) > 0) info.rect(x, bottom - Math.max(1, band), w, Math.max(1, band));
    }
  }
  ctx.fillStyle = p.ops;
  ctx.fill(ops);
  ctx.fillStyle = p.fail;
  ctx.fill(fail);
  ctx.fillStyle = p.info;
  ctx.fill(info);
  if (laneH >= 6) {
    ctx.strokeStyle = p.line;
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let lane = 1; lane < g.lanes; lane++) {
      const y = Math.round(box.y + lane * laneH) - 0.5;
      ctx.moveTo(box.x, y);
      ctx.lineTo(box.x + box.w, y);
    }
    ctx.stroke();
  }
}

export function drawAxis(ctx: CanvasRenderingContext2D, ticks: readonly AxisTick[], y: number, box: Box, p: Pick<GridPalette, "ink2" | "line">): void {
  ctx.fillStyle = p.ink2;
  ctx.strokeStyle = p.line;
  ctx.font = "12px 'Inter Variable', system-ui, sans-serif";
  ctx.textBaseline = "middle";
  ctx.textAlign = "center";
  for (const t of ticks) {
    const half = ctx.measureText(t.label).width / 2 + 2;
    ctx.fillText(t.label, Math.min(box.x + box.w - half, Math.max(box.x + half, t.x)), y);
  }
  ctx.textAlign = "left";
}
