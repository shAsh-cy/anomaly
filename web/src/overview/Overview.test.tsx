import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Op, TxnRef } from "../gen/types";
import { HistoryTimeline } from "../explorer/HistoryTimeline";
import { TimelineClient } from "./client";
import { InProcessTimeline } from "./inProcess";
import { canvasCalls } from "../test/setup";
import { jsonl, type TestTxn } from "./testHistory";

/** ResizeObserver stand-in that reports a fixed size at once. */
class FixedSize {
  constructor(private readonly cb: ResizeObserverCallback) {}
  observe(el: Element): void {
    const height = el.classList.contains("overview-plot") ? 64 : 140;
    this.cb([{ contentRect: { width: 800, height } } as unknown as ResizeObserverEntry], this as unknown as ResizeObserver);
  }
  disconnect(): void {}
}

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", FixedSize);
});
afterEach(() => {
  vi.unstubAllGlobals();
});

const op = (index: number, process: number, session: number, type: Op["type"], time: number): Op => ({ index, process, session, type, time, txn: [] });

function mount(txns: TestTxn[], witness: TxnRef[] = [], ops = new Map<number, Op>()) {
  const client = new TimelineClient(() => new InProcessTimeline());
  const r = render(() => <HistoryTimeline source={jsonl(txns)} txns={witness} ops={ops} edge={undefined} client={() => client} />);
  const overview = (): HTMLElement => {
    const el = r.container.querySelector<HTMLElement>(".overview");
    if (el === null) throw new Error("no overview");
    return el;
  };
  return { ...r, overview };
}

const many = (n: number, sessions: number): TestTxn[] =>
  Array.from({ length: n }, (_, i) => ({ process: i % sessions, session: i % sessions, start: i * 10, end: i * 10 + 5, type: i % 97 === 0 ? "fail" : "ok" }));

describe("overview strip", () => {
  it("loads, draws the grid, marks the anomaly and shows the window's transactions", async () => {
    // Witness: the transactions invoked at operations 2 and 4 (indices in time order).
    const ops = new Map([
      [2, op(2, 1, 1, "invoke", 10)],
      [3, op(3, 1, 1, "ok", 15)],
    ]);
    const v = mount(many(10, 2), [{ txn: 7, process: 1, session: 1, invoke: 2, complete: 3 }], ops);
    expect(v.overview().getAttribute("data-state")).toBe("loading");
    await waitFor(() => {
      expect(v.overview().getAttribute("data-state")).toBe("ready");
    });
    expect(screen.getByText("20 operations, 2 sessions, 1 failed, 1 anomaly transaction marked")).toBeTruthy();
    await waitFor(() => {
      expect(v.overview().getAttribute("data-grid-ms")).not.toBeNull();
    });
    const canvas = v.overview().querySelector("canvas");
    if (canvas === null) throw new Error("no canvas");
    await waitFor(() => {
      expect(canvasCalls(canvas).some((c) => c.startsWith("fill(path"))).toBe(true);
    });
    expect(canvasCalls(canvas).some((c) => c.startsWith("fillText(anomaly"))).toBe(true);
    expect(canvas.getAttribute("aria-label")).toContain("1 anomaly transactions marked");
    expect(screen.getByText(/Anomaly transaction T7 at \+10 ns on session 1/)).toBeTruthy();
    await waitFor(() => {
      expect(v.container.querySelector(".timeline-caption")?.textContent).toMatch(/transactions$/);
    });
  });

  it("moves and resizes the window with the keyboard and resets it", async () => {
    const v = mount(many(100, 4));
    const brush = await waitFor(() => {
      const el = v.container.querySelector<HTMLElement>(".overview-brush");
      if (el === null) throw new Error("no brush");
      return el;
    });
    expect(brush.getAttribute("role")).toBe("slider");
    expect(brush.getAttribute("aria-label")).toBe("Timeline window");
    expect(brush.getAttribute("aria-valuetext")).toBe("from 0 to +995 ns of 995 ns");
    fireEvent.keyDown(brush, { key: "ArrowLeft", shiftKey: true });
    expect(brush.getAttribute("aria-valuetext")).toBe("from 0 to +896 ns of 995 ns");
    fireEvent.keyDown(brush, { key: "ArrowRight" });
    expect(brush.getAttribute("aria-valuetext")).toBe("from +90 ns to +985 ns of 995 ns");
    fireEvent.keyDown(brush, { key: "Home" });
    expect(brush.getAttribute("aria-valuenow")).toBe("45");
    fireEvent.keyDown(brush, { key: "x" });
    fireEvent.click(screen.getByText("Show all"));
    expect(brush.getAttribute("aria-valuetext")).toBe("from 0 to +995 ns of 995 ns");
  });

  it("brushes with the pointer: a new window, a move and an edge drag", async () => {
    const v = mount(many(100, 4));
    await waitFor(() => {
      expect(v.container.querySelector(".overview-brush")).not.toBeNull();
    });
    const plot = v.container.querySelector<HTMLElement>(".overview-plot");
    const brush = v.container.querySelector<HTMLElement>(".overview-brush");
    if (plot === null || brush === null) throw new Error("no plot");
    for (let i = 0; i < 7; i++) fireEvent.keyDown(brush, { key: "ArrowLeft", shiftKey: true });
    expect(brush.getAttribute("aria-valuetext")).toBe("from 0 to +476 ns of 995 ns");
    // The plot spans x 100 to 792 of 800: press outside the window and drag a new one.
    fireEvent.pointerDown(plot, { clientX: 600, button: 0, pointerId: 1 });
    fireEvent.pointerMove(plot, { clientX: 700, pointerId: 1 });
    fireEvent.pointerUp(plot, { pointerId: 1 });
    await waitFor(() => {
      expect(brush.getAttribute("aria-valuetext")).toBe("from +719 ns to +863 ns of 995 ns");
    });
    // Press inside and drag: the window moves.
    fireEvent.pointerDown(plot, { clientX: 650, button: 0, pointerId: 1 });
    fireEvent.pointerMove(plot, { clientX: 600, pointerId: 1 });
    fireEvent.pointerUp(plot, { pointerId: 1 });
    await waitFor(() => {
      expect(brush.getAttribute("aria-valuetext")).toBe("from +647 ns to +791 ns of 995 ns");
    });
    // Drag the right edge.
    const hiEdge = Number.parseFloat(brush.style.left) + Number.parseFloat(brush.style.width);
    fireEvent.pointerDown(plot, { clientX: hiEdge, button: 0, pointerId: 1 });
    fireEvent.pointerMove(plot, { clientX: 780, pointerId: 1 });
    fireEvent.pointerCancel(plot, { pointerId: 1 });
    await waitFor(() => {
      expect(brush.getAttribute("aria-valuetext")).toBe("from +647 ns to +978 ns of 995 ns");
    });
    // Other buttons do nothing.
    fireEvent.pointerDown(plot, { clientX: 100, button: 2, pointerId: 1 });
    fireEvent.pointerMove(plot, { clientX: 300, pointerId: 1 });
    expect(brush.getAttribute("aria-valuetext")).toBe("from +647 ns to +978 ns of 995 ns");
  });

  it("collapses thousands of sessions into rows with a count", async () => {
    const v = mount(many(3000, 3000));
    await waitFor(() => {
      expect(v.overview().getAttribute("data-grid-ms")).not.toBeNull();
    });
    expect(screen.getByText(/6,000 operations, 3,000 sessions/)).toBeTruthy();
    const canvas = v.overview().querySelector("canvas");
    if (canvas === null) throw new Error("no canvas");
    await waitFor(() => {
      expect(canvasCalls(canvas).some((c) => c.startsWith("fillText(3,000 sessions"))).toBe(true);
    });
    expect(canvasCalls(canvas).some((c) => c.startsWith("fillText(in 11 rows"))).toBe(true);
    // 3,000 transactions exceed the detailed timeline's cap: the window is aggregated.
    await waitFor(() => {
      expect(v.container.querySelector(".timeline-caption")?.textContent).toMatch(/narrow the window/);
    });
  });

  it("labels the lane of a one-session history and says there is no anomaly", async () => {
    const v = mount(many(3, 1));
    await waitFor(() => {
      expect(screen.getByText(/6 operations, 1 session, 1 failed, no anomaly to mark/)).toBeTruthy();
    });
    expect(screen.queryByText("Back to the anomaly")).toBeNull();
    const canvas = v.overview().querySelector("canvas");
    if (canvas === null) throw new Error("no canvas");
    await waitFor(() => {
      expect(canvasCalls(canvas).some((c) => c.startsWith("fillText(session 0"))).toBe(true);
    });
  });

  it("shows empty, unsupported and unreadable states", async () => {
    const empty = mount([]);
    await waitFor(() => {
      expect(screen.getByText("This history has no operations.")).toBeTruthy();
    });
    expect(empty.overview().getAttribute("data-state")).toBe("empty");
    empty.unmount();
    const client = new TimelineClient(() => new InProcessTimeline());
    const other = render(() => <HistoryTimeline source="{:type :ok}" txns={[]} ops={new Map()} edge={undefined} client={() => client} />);
    await waitFor(() => {
      expect(screen.getByText("The overview reads Anomaly JSONL histories only")).toBeTruthy();
    });
    other.unmount();
    const none = new TimelineClient(() => {
      throw new Error("no workers");
    });
    render(() => <HistoryTimeline source="x" txns={[]} ops={new Map()} edge={undefined} client={() => none} />);
    await waitFor(() => {
      expect(screen.getByText("The overview could not read this history")).toBeTruthy();
    });
  });

  it("shows only the detailed timeline without a source", () => {
    const r = render(() => <HistoryTimeline source={null} txns={[]} ops={new Map()} edge={undefined} />);
    expect(r.container.querySelector(".overview")).toBeNull();
    expect(r.container.querySelector(".timeline")).not.toBeNull();
  });
});
