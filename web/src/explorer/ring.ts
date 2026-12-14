/**
 * Deterministic ring layout for witness cycles of 1 to 8 transactions
 * (ADR 0003): nodes on an ellipse starting at the top and going clockwise,
 * edges as quadratic curves bowed away from the centre. Pure function of
 * its inputs; no randomness, no iteration to a fixed point.
 */

export interface RingBox {
  width: number;
  height: number;
}

export interface RingNode {
  /** Position in cycle order. */
  index: number;
  /** Centre of the card. */
  x: number;
  y: number;
  /** Card size. */
  w: number;
  h: number;
}

export interface RingEdgeGeometry {
  /** Index of the edge in the input. */
  index: number;
  /** SVG path data. */
  path: string;
  /** Label anchor (curve midpoint). */
  labelX: number;
  labelY: number;
}

export interface RingLayout {
  nodes: RingNode[];
  edges: RingEdgeGeometry[];
}

/** Card size for a cycle of `n`; narrower cards in a phone-sized box. */
export function cardSize(n: number, boxWidth = 640): { w: number; h: number } {
  const h = n <= 3 ? 84 : n <= 5 ? 76 : 68;
  if (boxWidth < 480) return { w: n <= 3 ? 144 : n <= 5 ? 112 : 96, h };
  return { w: n <= 3 ? 168 : n <= 5 ? 148 : 124, h };
}

/** The drawing box: wide on desktop; portrait, taller for long cycles, on phones. */
export function ringBox(n: number, narrow: boolean): RingBox {
  if (!narrow) return { width: 640, height: 400 };
  return { width: 360, height: n <= 3 ? 400 : n <= 5 ? 500 : 600 };
}

const round = (v: number): number => Math.round(v * 100) / 100;

/** Place `n` cards on an ellipse inside `box`. */
export function ringNodes(n: number, box: RingBox): RingNode[] {
  const { w, h } = cardSize(n, box.width);
  const cx = box.width / 2;
  const cy = box.height / 2;
  if (n <= 1) return n === 1 ? [{ index: 0, x: round(cx), y: round(cy), w, h }] : [];
  const rx = Math.max(0, box.width / 2 - w / 2 - 8);
  const ry = Math.max(0, box.height / 2 - h / 2 - 8);
  const nodes: RingNode[] = [];
  for (let i = 0; i < n; i++) {
    const angle = -Math.PI / 2 + (2 * Math.PI * i) / n;
    nodes.push({ index: i, x: round(cx + rx * Math.cos(angle)), y: round(cy + ry * Math.sin(angle)), w, h });
  }
  return nodes;
}

/** Distance from a card centre to its border along direction (dx, dy). */
function exitDistance(node: RingNode, dx: number, dy: number): number {
  const len = Math.hypot(dx, dy);
  if (len === 0) return 0;
  const ux = Math.abs(dx / len);
  const uy = Math.abs(dy / len);
  const tx = ux === 0 ? Infinity : node.w / 2 / ux;
  const ty = uy === 0 ? Infinity : node.h / 2 / uy;
  return Math.min(tx, ty);
}

/**
 * Curve from node `a` to node `b`, bowed to the right of the travel
 * direction (outward for a clockwise ring). Two edges between the same pair
 * in opposite directions therefore bow to opposite sides.
 */
export function curve(a: RingNode, b: RingNode, bow: number): Omit<RingEdgeGeometry, "index"> {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len = Math.hypot(dx, dy) || 1;
  const nx = -dy / len;
  const ny = dx / len;
  const cx = (a.x + b.x) / 2 - nx * bow;
  const cy = (a.y + b.y) / 2 - ny * bow;
  const startGap = exitDistance(a, cx - a.x, cy - a.y) + 2;
  const endGap = exitDistance(b, cx - b.x, cy - b.y) + 6;
  const sLen = Math.hypot(cx - a.x, cy - a.y) || 1;
  const eLen = Math.hypot(cx - b.x, cy - b.y) || 1;
  const sx = a.x + ((cx - a.x) / sLen) * startGap;
  const sy = a.y + ((cy - a.y) / sLen) * startGap;
  const ex = b.x + ((cx - b.x) / eLen) * endGap;
  const ey = b.y + ((cy - b.y) / eLen) * endGap;
  const labelX = 0.25 * sx + 0.5 * cx + 0.25 * ex;
  const labelY = 0.25 * sy + 0.5 * cy + 0.25 * ey;
  return {
    path: `M ${round(sx)} ${round(sy)} Q ${round(cx)} ${round(cy)} ${round(ex)} ${round(ey)}`,
    labelX: round(labelX),
    labelY: round(labelY),
  };
}

/**
 * Lay out a cycle. `edges` refer to node positions (indices into the
 * cycle's transaction list); edges whose ends are unknown are skipped.
 */
export function layoutRing(
  n: number,
  edges: readonly { from: number; to: number }[],
  box: RingBox,
): RingLayout {
  const nodes = ringNodes(n, box);
  const bow = n <= 2 ? Math.min(box.width, box.height) * 0.22 : 28;
  const out: RingEdgeGeometry[] = [];
  edges.forEach((e, index) => {
    const a = nodes[e.from];
    const b = nodes[e.to];
    if (a === undefined || b === undefined || e.from === e.to) return;
    out.push({ index, ...curve(a, b, bow) });
  });
  return { nodes, edges: out };
}
