import { describe, expect, it } from "vitest";
import { cardSize, curve, layoutRing, ringBox, ringNodes } from "./ring";

const BOX = { width: 640, height: 400 };

describe("ring layout", () => {
  it("is deterministic: same input, identical output", () => {
    const edges = [
      { from: 0, to: 1 },
      { from: 1, to: 2 },
      { from: 2, to: 0 },
    ];
    expect(layoutRing(3, edges, BOX)).toEqual(layoutRing(3, edges, BOX));
    expect(JSON.stringify(layoutRing(8, [], BOX))).toBe(JSON.stringify(layoutRing(8, [], BOX)));
  });

  it("starts at the top and goes clockwise", () => {
    const nodes = ringNodes(4, BOX);
    const { w, h } = cardSize(4);
    expect(nodes[0]).toEqual({ index: 0, x: 320, y: h / 2 + 8, w, h });
    expect(nodes[1]?.x).toBeGreaterThan(320);
    expect(nodes[1]?.y).toBeCloseTo(200);
    expect(nodes[2]?.y).toBeGreaterThan(200);
    expect(nodes[3]?.x).toBeLessThan(320);
  });

  it("keeps every card inside the box for 1 to 8 transactions", () => {
    for (let n = 1; n <= 8; n++) {
      for (const node of ringNodes(n, BOX)) {
        expect(node.x - node.w / 2).toBeGreaterThanOrEqual(0);
        expect(node.x + node.w / 2).toBeLessThanOrEqual(BOX.width);
        expect(node.y - node.h / 2).toBeGreaterThanOrEqual(0);
        expect(node.y + node.h / 2).toBeLessThanOrEqual(BOX.height);
      }
    }
    expect(ringNodes(0, BOX)).toEqual([]);
    expect(ringNodes(1, BOX)[0]).toMatchObject({ x: 320, y: 200 });
  });

  it("never overlaps cards, on desktop or phone boxes", () => {
    for (const narrow of [false, true]) {
      for (let n = 2; n <= 8; n++) {
        const nodes = ringNodes(n, ringBox(n, narrow));
        for (const a of nodes) {
          for (const b of nodes) {
            if (a.index >= b.index) continue;
            const apart = Math.abs(a.x - b.x) >= (a.w + b.w) / 2 || Math.abs(a.y - b.y) >= (a.h + b.h) / 2;
            expect(apart, `n=${n} narrow=${narrow} ${a.index}/${b.index}`).toBe(true);
          }
        }
      }
    }
  });

  it("shrinks cards as cycles grow", () => {
    expect(cardSize(2).w).toBeGreaterThan(cardSize(5).w);
    expect(cardSize(5).w).toBeGreaterThan(cardSize(8).w);
  });

  it("bows the two edges of a 2-cycle to opposite sides", () => {
    const layout = layoutRing(2, [{ from: 0, to: 1 }, { from: 1, to: 0 }], BOX);
    const [a, b] = layout.edges;
    expect(a?.labelX).toBeGreaterThan(320);
    expect(b?.labelX).toBeLessThan(320);
  });

  it("bows ring edges away from the centre", () => {
    const layout = layoutRing(3, [{ from: 0, to: 1 }], BOX);
    const nodes = layout.nodes;
    const e = layout.edges[0];
    if (e === undefined || nodes[0] === undefined || nodes[1] === undefined) throw new Error("layout");
    const mid = { x: (nodes[0].x + nodes[1].x) / 2, y: (nodes[0].y + nodes[1].y) / 2 };
    const dCentre = (p: { x: number; y: number }) => Math.hypot(p.x - 320, p.y - 200);
    expect(dCentre({ x: e.labelX, y: e.labelY })).toBeGreaterThan(dCentre(mid));
  });

  it("skips edges with unknown or identical ends", () => {
    const layout = layoutRing(3, [{ from: 0, to: 5 }, { from: 1, to: 1 }, { from: -1, to: 0 }, { from: 2, to: 0 }], BOX);
    expect(layout.edges.map((e) => e.index)).toEqual([3]);
  });

  it("starts and ends curves outside the cards", () => {
    const a = { index: 0, x: 100, y: 100, w: 100, h: 50 };
    const b = { index: 1, x: 400, y: 100, w: 100, h: 50 };
    const c = curve(a, b, 0);
    const m = /^M (\S+) (\S+) Q \S+ \S+ (\S+) (\S+)$/.exec(c.path);
    expect(m).not.toBeNull();
    expect(Number(m?.[1])).toBeGreaterThanOrEqual(150);
    expect(Number(m?.[3])).toBeLessThanOrEqual(350);
    expect(curve(a, a, 0).path).toContain("M");
  });
});
