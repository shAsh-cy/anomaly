import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createExplorerState } from "../app/scenarios";
import { Explorer } from "./Explorer";
import RibbonView from "../views/Ribbon";
import { fixtureFetch } from "../test/fixtures";
import { canvasCalls } from "../test/setup";
import { anomalyOf, SCENARIOS } from "../test/fixtures";
import { CycleViewer } from "./CycleViewer";
import type { Op } from "../gen/types";

function mount(overrides: Record<string, unknown> = {}) {
  vi.stubGlobal("fetch", fixtureFetch(overrides));
  const onOpen = vi.fn();
  let state!: ReturnType<typeof createExplorerState>;
  const r = render(() => {
    state = createExplorerState();
    return (
      <>
        <Explorer state={state} onOpenRibbon={onOpen} />
        <RibbonView state={state} onBack={() => undefined} />
      </>
    );
  });
  return { ...r, onOpen, state: () => state };
}

beforeEach(() => {
  vi.unstubAllGlobals();
});
afterEach(() => {
  vi.unstubAllGlobals();
});

describe("Explorer", () => {
  it("renders ring, timeline and narration of the default scenario", async () => {
    const { container } = mount();
    await screen.findByText("Fixture: a predicate read misses a row", { selector: "h1" });
    expect(container.querySelectorAll(".ring-edge")).toHaveLength(2);
    expect(container.querySelectorAll(".ring-node")).toHaveLength(2);
    expect(screen.getByText("G-single-predicate", { selector: ".chip" })).toBeTruthy();
    expect(container.querySelector('.ring-edge[aria-pressed="true"]')?.getAttribute("aria-label")).toBe(
      "T2 rw T3, predicate, rule H4-hi, dotted line",
    );
    expect(screen.getByText(/so T2 read absent, 11 or 12 and precedes T3/, { selector: ".step-text" })).toBeTruthy();
    const canvas = container.querySelector<HTMLCanvasElement>(".timeline-canvas canvas");
    if (canvas === null) throw new Error("no canvas");
    await waitFor(() => {
      expect(canvasCalls(canvas).some((c) => c.startsWith("fillText(T2"))).toBe(true);
    });
    expect(canvas.getAttribute("aria-label")).toContain("highlighted: T2 and T3");
  });

  it("moves the selection with arrow keys in ring and narration", async () => {
    const { container } = mount();
    await screen.findByText(/so T2 read absent/, { selector: ".step-text" });
    const edge0 = container.querySelector<SVGGElement>('[data-edge="0"]');
    if (edge0 === null) throw new Error("edge");
    fireEvent.keyDown(edge0, { key: "ArrowRight" });
    expect(container.querySelector('[data-edge="1"]')?.getAttribute("aria-pressed")).toBe("true");
    expect(container.querySelector('[data-step="1"]')?.getAttribute("aria-pressed")).toBe("true");
    const step1 = container.querySelector<HTMLButtonElement>('[data-step="1"]');
    if (step1 === null) throw new Error("step");
    fireEvent.keyDown(step1, { key: "ArrowDown" });
    expect(container.querySelector('[data-edge="0"]')?.getAttribute("aria-pressed")).toBe("true");
    fireEvent.keyDown(edge0, { key: "End" });
    expect(container.querySelector('[data-edge="1"]')?.getAttribute("aria-pressed")).toBe("true");
    fireEvent.keyDown(edge0, { key: "Enter" });
    expect(container.querySelector('[data-edge="0"]')?.getAttribute("aria-pressed")).toBe("true");
    fireEvent.keyDown(edge0, { key: "x" });
    fireEvent.click(container.querySelector('[data-edge="1"]') ?? edge0);
    expect(container.querySelector('[data-step="1"]')?.getAttribute("aria-pressed")).toBe("true");
  });

  it("switches scenario and lane mode, opens the ribbon", async () => {
    const { container, onOpen } = mount();
    await screen.findByText(/so T2 read absent/, { selector: ".step-text" });
    fireEvent.click(screen.getByText("Open in predicate ribbon"));
    expect(onOpen).toHaveBeenCalled();
    fireEvent.click(screen.getByText("by session"));
    expect(screen.getByText("by session").getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(screen.getByText("Fixture: a cycle through real time"));
    await screen.findByText("T0 completed before T1 was invoked (real-time order).");
    expect(container.querySelectorAll(".ring-edge")).toHaveLength(3);
    expect(screen.getByText("This anomaly has no predicate edges")).toBeTruthy();
    fireEvent.click(screen.getByText("Fixture: a history with no anomalies"));
    await screen.findByText("The checker found no anomalies in this history");
    expect(container.querySelector("table.verdicts")).not.toBeNull();
  });

  it("shows the ribbon for the selected predicate edge", async () => {
    const { container } = mount();
    await screen.findByText(/Predicate ribbon: T2 rw T3, row 7/);
    expect([...container.querySelectorAll(".ribbon-match")].map((c) => c.textContent)).toEqual([
      "does not match",
      "does not match",
      "does not match",
      "matches",
    ]);
    fireEvent.click(screen.getByText("Fixture: predicate write skew"));
    await screen.findByText(/Predicate ribbon: T0 rw T1, row 7/);
    fireEvent.click(screen.getByText("T1 rw T0", { selector: "button" }));
    await screen.findByText(/Predicate ribbon: T1 rw T0, row 8/);
  });

  it("offers a choice when a report has several anomalies", async () => {
    const two = JSON.parse(JSON.stringify((await (await fixtureFetch()("/data/scenarios/fx-write-skew.json")).json()) as object)) as {
      report: { anomalies: { id: number; name: string }[] };
    };
    const first = two.report.anomalies[0];
    if (first === undefined) throw new Error("fixture");
    two.report.anomalies.push({ ...first, id: 1, name: "G2-copy" });
    mount({ "scenarios/fx-predicate-miss.json": { ...two, id: "fx-predicate-miss" } });
    const select = await screen.findByRole("combobox");
    fireEvent.change(select, { target: { value: "1" } });
    await screen.findByText("G2-copy", { selector: ".chip" });
  });

  it("clamps a long description behind a toggle", async () => {
    const raw = (await (await fixtureFetch()("/data/scenarios/fx-predicate-miss.json")).json()) as Record<string, unknown>;
    const { container } = mount({ "scenarios/fx-predicate-miss.json": { ...raw, description: "word ".repeat(60).trim() } });
    const toggle = await screen.findByText("Show the full description");
    expect(container.querySelector(".scenario-desc.is-clamped")).not.toBeNull();
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(container.querySelector(".scenario-desc.is-clamped")).toBeNull();
    expect(screen.getByText("Show less")).toBeTruthy();
  });

  it("shows designed states for missing and invalid data", async () => {
    mount({ "scenarios/index.json": undefined });
    vi.stubGlobal("fetch", () => Promise.resolve(new Response("", { status: 404 })));
    const a = render(() => <Explorer state={createExplorerState()} onOpenRibbon={() => undefined} />);
    await a.findByText("No scenarios in this build");
    a.unmount();
    vi.stubGlobal("fetch", fixtureFetch({ "scenarios/index.json": { v: 1 } }));
    const b = render(() => <Explorer state={createExplorerState()} onOpenRibbon={() => undefined} />);
    await b.findByText("The scenario index is not valid");
    b.unmount();
    vi.stubGlobal("fetch", fixtureFetch({ "scenarios/index.json": { v: 1, generated_by: "x", generated_at: "y", scenarios: [] } }));
    const c = render(() => <Explorer state={createExplorerState()} onOpenRibbon={() => undefined} />);
    await c.findByText("The scenario index is empty");
    c.unmount();
    vi.stubGlobal("fetch", fixtureFetch({ "scenarios/fx-predicate-miss.json": { v: 1 } }));
    const d = render(() => <Explorer state={createExplorerState()} onOpenRibbon={() => undefined} />);
    await d.findByText("Scenario file is not valid");
    d.unmount();
    vi.stubGlobal("fetch", (url: string) =>
      url.endsWith("index.json") ? fixtureFetch()(url) : Promise.resolve(new Response("", { status: 404 })),
    );
    const e = render(() => <Explorer state={createExplorerState()} onOpenRibbon={() => undefined} />);
    await e.findByText("Scenario file not found");
  });
});

describe("CycleViewer for an anomaly that is not a cycle", () => {
  it("shows the transactions and the checker's detail once", () => {
    const base = anomalyOf(SCENARIOS.miss);
    const anomaly = { ...base, class: { kind: "single" as const, which: "G1a" as const }, name: "G1a", edges: [], detail: "T3 read a failed write." };
    const ops = new Map<number, Op>();
    const { container } = render(() => (
      <CycleViewer anomaly={anomaly} tables={[]} ops={ops} selected={0} onSelect={() => undefined} head={<h1>x</h1>} />
    ));
    expect(container.querySelectorAll(".txn-card")).toHaveLength(base.txns.length);
    expect(screen.getAllByText("T3 read a failed write.")).toHaveLength(1);
    expect(screen.getByText("Why this is an anomaly")).toBeTruthy();
    expect(container.querySelector(".legend")).toBeNull();
  });
});
