/**
 * Test setup: jsdom has no canvas, so give every canvas a 2D context that
 * records calls, letting the timeline renderer run in unit tests.
 */
export interface FakeContext {
  calls: string[];
}

const contexts = new WeakMap<HTMLCanvasElement, FakeContext>();

function fakeContext(): CanvasRenderingContext2D & FakeContext {
  const calls: string[] = [];
  const target: Record<string, unknown> = { calls };
  return new Proxy(target, {
    get(obj, key: string) {
      if (key in obj) return obj[key];
      if (key === "measureText") return (text: string) => ({ width: text.length * 6 });
      return (...args: unknown[]) => {
        calls.push(`${key}(${args.map(String).join(",")})`);
      };
    },
    set(obj, key: string, value: unknown) {
      obj[key] = value;
      return true;
    },
  }) as unknown as CanvasRenderingContext2D & FakeContext;
}

if (typeof HTMLCanvasElement !== "undefined") Object.defineProperty(HTMLCanvasElement.prototype, "getContext", {
  configurable: true,
  value(this: HTMLCanvasElement) {
    let ctx = contexts.get(this);
    if (ctx === undefined) {
      ctx = fakeContext();
      contexts.set(this, ctx);
    }
    return ctx;
  },
});

/** jsdom has no Path2D: a stand-in that records rectangles. */
class FakePath2D {
  rects: number[][] = [];
  rect(...args: number[]): void {
    this.rects.push(args);
  }
  toString(): string {
    return `path(${this.rects.length})`;
  }
}
if (typeof globalThis.Path2D === "undefined") Object.defineProperty(globalThis, "Path2D", { configurable: true, value: FakePath2D });

/** jsdom has no PointerEvent: a mouse event with a pointer id. */
if (typeof window !== "undefined" && typeof window.PointerEvent === "undefined") {
  class FakePointerEvent extends MouseEvent {
    readonly pointerId: number;
    constructor(type: string, init: PointerEventInit = {}) {
      super(type, init);
      this.pointerId = init.pointerId ?? 0;
    }
  }
  Object.defineProperty(window, "PointerEvent", { configurable: true, value: FakePointerEvent });
}

export function canvasCalls(canvas: HTMLCanvasElement): string[] {
  return contexts.get(canvas)?.calls ?? [];
}

// Unmount components rendered by a test before the next one starts.
if (typeof document !== "undefined") {
  const { afterEach } = await import("vitest");
  const { cleanup } = await import("@solidjs/testing-library");
  afterEach(cleanup);
}
