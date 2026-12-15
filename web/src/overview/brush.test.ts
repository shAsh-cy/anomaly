// @vitest-environment node
import { describe, expect, it } from "vitest";
import { clampSpan, defaultSpan, grabAt, keySpan, moveBy, offset, percent, resizeEdge, spanBetween, valueText } from "./brush";
import { axisTicks, niceStep } from "./axis";

const domain = { lo: 0, hi: 1000 };

describe("brush", () => {
  it("clamps into the domain with a minimum width", () => {
    expect(clampSpan({ lo: -50, hi: 50 }, domain)).toEqual({ lo: 0, hi: 100 });
    expect(clampSpan({ lo: 980, hi: 1080 }, domain)).toEqual({ lo: 900, hi: 1000 });
    expect(clampSpan({ lo: 10, hi: 10 }, domain)).toEqual({ lo: 10, hi: 12 });
    expect(clampSpan({ lo: -5, hi: 5000 }, domain)).toEqual(domain);
  });

  it("moves keeping the width and resizes one edge", () => {
    expect(moveBy({ lo: 100, hi: 200 }, 50, domain)).toEqual({ lo: 150, hi: 250 });
    expect(moveBy({ lo: 100, hi: 200 }, 5000, domain)).toEqual({ lo: 900, hi: 1000 });
    expect(resizeEdge({ lo: 100, hi: 200 }, "hi", 50, domain)).toEqual({ lo: 100, hi: 250 });
    expect(resizeEdge({ lo: 100, hi: 200 }, "hi", -500, domain)).toEqual({ lo: 100, hi: 102 });
    expect(resizeEdge({ lo: 100, hi: 200 }, "lo", -500, domain)).toEqual({ lo: 0, hi: 200 });
    expect(resizeEdge({ lo: 100, hi: 200 }, "lo", 500, domain)).toEqual({ lo: 198, hi: 200 });
  });

  it("builds a window from a drag in either direction", () => {
    expect(spanBetween(300, 100, domain)).toEqual({ lo: 100, hi: 300 });
    expect(spanBetween(500, 500, domain)).toEqual({ lo: 499, hi: 501 });
  });

  it("defaults to the anomaly with half its width on each side, or the whole history", () => {
    expect(defaultSpan(domain, null)).toEqual(domain);
    expect(defaultSpan(domain, { lo: 400, hi: 500 })).toEqual({ lo: 350, hi: 550 });
    expect(defaultSpan(domain, { lo: 0, hi: 0 })).toEqual({ lo: 0, hi: 2 });
  });

  it("tells what a press grabs", () => {
    expect(grabAt(100, 100, 300, 1000)).toBe("lo");
    expect(grabAt(305, 100, 300, 1000)).toBe("hi");
    expect(grabAt(200, 100, 300, 1000)).toBe("move");
    expect(grabAt(50, 100, 300, 1000)).toBe("new");
    expect(grabAt(400, 100, 300, 1000)).toBe("new");
    // A window over the whole plot cannot move: a press inside starts a new one.
    expect(grabAt(500, 0, 1000, 1000)).toBe("new");
  });

  it("moves with arrow keys, resizes with shift, jumps with Home, End and page keys", () => {
    const s = { lo: 400, hi: 500 };
    expect(keySpan("ArrowRight", false, s, domain)).toEqual({ lo: 410, hi: 510 });
    expect(keySpan("ArrowLeft", false, s, domain)).toEqual({ lo: 390, hi: 490 });
    expect(keySpan("ArrowUp", false, s, domain)).toEqual({ lo: 410, hi: 510 });
    expect(keySpan("ArrowDown", false, s, domain)).toEqual({ lo: 390, hi: 490 });
    expect(keySpan("ArrowRight", true, s, domain)).toEqual({ lo: 400, hi: 510 });
    expect(keySpan("ArrowLeft", true, s, domain)).toEqual({ lo: 400, hi: 490 });
    expect(keySpan("PageUp", false, s, domain)).toEqual({ lo: 500, hi: 600 });
    expect(keySpan("PageDown", false, s, domain)).toEqual({ lo: 300, hi: 400 });
    expect(keySpan("Home", false, s, domain)).toEqual({ lo: 0, hi: 100 });
    expect(keySpan("End", false, s, domain)).toEqual({ lo: 900, hi: 1000 });
    expect(keySpan("a", false, s, domain)).toBeNull();
  });

  it("describes the window for assistive technology", () => {
    expect(offset(5, 5)).toBe("0");
    expect(offset(2_000_005, 5)).toBe("+2.0 ms");
    expect(valueText({ lo: 0, hi: 1500 }, { lo: 0, hi: 3000 })).toBe("from 0 to +1.5 us of 3.0 us");
    expect(percent({ lo: 0, hi: 1000 }, domain)).toBe(50);
    expect(percent({ lo: 0, hi: 0 }, { lo: 0, hi: 0 })).toBe(0);
  });
});

describe("axis", () => {
  it("places ticks at round offsets from the origin", () => {
    const t = axisTicks(0, 1000, 0, 100, 500);
    expect(t[0]).toEqual({ x: 100, label: "0" });
    expect(t[1]?.label).toBe("+500 ns");
    const mid = axisTicks(250, 1000, 0, 0, 400);
    expect(mid[0]?.label).toBe("+500 ns");
    expect(axisTicks(5, 5, 0, 0, 100)).toEqual([]);
    expect(niceStep(1000, 5)).toBe(200);
  });
});
