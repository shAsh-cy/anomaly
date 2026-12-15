/** Visual encoding of edges: colour token, line style and text label. */
import type { EdgeKind, EdgeSource, WitnessEdge } from "../gen/types";

export type EdgeFamily = "ww" | "wr" | "rw" | "order";

export function edgeFamily(kind: EdgeKind): EdgeFamily {
  return kind === "ww" || kind === "wr" || kind === "rw" ? kind : "order";
}

export interface EdgeStyle {
  family: EdgeFamily;
  /** CSS custom property holding the colour. */
  colorVar: string;
  /** SVG stroke-dasharray; empty for solid. */
  dash: string;
  /** Short text label, never colour alone. */
  label: string;
  /** Name of the line style for legends and screen readers. */
  lineName: string;
}

const LINE: Record<EdgeFamily, { dash: string; lineName: string }> = {
  ww: { dash: "", lineName: "solid line" },
  wr: { dash: "8 5", lineName: "dashed line" },
  rw: { dash: "0.1 7", lineName: "dotted line" },
  order: { dash: "10 4 2 4", lineName: "dash-dot line" },
};

export const FAMILY_TEXT: Record<EdgeFamily, string> = {
  ww: "write-write: the target transaction overwrote the source transaction's write",
  wr: "write-read: the target transaction read the source transaction's write",
  rw: "read-write (anti-dependency): the target transaction overwrote what the source transaction read",
  order: "order: real-time, process or session order",
};

export function sourceLabel(source: EdgeSource): string {
  return source === "predicate" ? "predicate" : source === "item" ? "item" : "order";
}

export function edgeStyle(edge: Pick<WitnessEdge, "kind" | "source">): EdgeStyle {
  const family = edgeFamily(edge.kind);
  const line = LINE[family];
  const label = family === "order" ? edge.kind : `${edge.kind} ${sourceLabel(edge.source)}`;
  return { family, colorVar: `var(--edge-${family})`, dash: line.dash, label, lineName: line.lineName };
}

export const LEGEND: { family: EdgeFamily; label: string }[] = [
  { family: "ww", label: "ww" },
  { family: "wr", label: "wr" },
  { family: "rw", label: "rw" },
  { family: "order", label: "order" },
];

export function lineFor(family: EdgeFamily): { dash: string; lineName: string } {
  return LINE[family];
}
