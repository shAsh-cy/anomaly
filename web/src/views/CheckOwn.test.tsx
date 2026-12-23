import { fireEvent, render, screen } from "@solidjs/testing-library";
import { describe, expect, it } from "vitest";
import CheckOwnView, { mb, progressInfo } from "./CheckOwn";
import type { WorkerLike } from "../worker/client";
import type { CheckRequest, FromWorker, StartRequest, ToWorker } from "../worker/protocol";
import { SCENARIOS } from "../test/fixtures";
import { currentToasts } from "../components/Toast";

const READY: FromWorker = {
  type: "ready",
  startup: { compileMs: 30, instantiateMs: 5, totalMs: 35, compiled: true },
  module: {},
};

class FakeWorker implements WorkerLike {
  sent: CheckRequest[] = [];
  starts: StartRequest[] = [];
  terminated = false;
  onmessage: ((event: MessageEvent<FromWorker>) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;
  postMessage(msg: ToWorker): void {
    if (msg.type === "check") this.sent.push(msg);
    else this.starts.push(msg);
  }
  terminate(): void {
    this.terminated = true;
  }
  emit(msg: FromWorker): void {
    this.onmessage?.(new MessageEvent("message", { data: msg }));
  }
}

function mount(maxBytes = 1000) {
  const workers: FakeWorker[] = [];
  const r = render(() => (
    <CheckOwnView
      maxBytes={maxBytes}
      workerFactory={() => {
        const w = new FakeWorker();
        workers.push(w);
        return w;
      }}
    />
  ));
  const input = r.container.querySelector<HTMLInputElement>('input[type="file"]');
  if (input === null) throw new Error("no input");
  const choose = (name: string, size: number): void => {
    const file = new File(["x".repeat(size)], name);
    fireEvent.change(input, { target: { files: [file] } });
  };
  const worker = (): FakeWorker => {
    const w = workers.at(-1);
    if (w === undefined) throw new Error("no worker");
    return w;
  };
  const state = (): string | null => r.container.querySelector(".own-status")?.getAttribute("data-state") ?? null;
  return { ...r, choose, worker, workers, state };
}

const result = (over: Partial<typeof SCENARIOS.miss.report> = {}) => ({
  report: { ...SCENARIOS.miss.report, ...over },
  timing: { checkMs: 12.5, checkNumber: 1 },
  tables: ["t0"],
  ops: [],
});

describe("Check your own view", () => {
  it("says nothing leaves the browser and starts empty", () => {
    const v = mount();
    expect(screen.getByText(/Nothing leaves the browser\./)).toBeTruthy();
    expect(v.state()).toBe("empty");
  });

  it("walks loading, reading progress, checking and anomalies found", () => {
    const v = mount();
    expect(screen.getByText("Starting the checker")).toBeTruthy();
    expect(v.worker().starts).toEqual([{ type: "start", module: null }]);
    v.worker().emit(READY);
    expect(screen.getByText(/Checker ready: compiled and started in 35 ms/)).toBeTruthy();
    v.choose("h.jsonl", 10);
    expect(v.state()).toBe("loading");
    const req = v.worker().sent[0];
    if (req === undefined) throw new Error("no request");
    expect(req.options).toEqual({ maxBytes: 1000, stepBudget: 1_000_000 });
    v.worker().emit({ type: "progress", id: req.id, stage: "reading", loaded: 5, total: 10 });
    expect(screen.getByText(/Reading h\.jsonl/)).toBeTruthy();
    expect(screen.getByLabelText("Reading progress")).toBeTruthy();
    v.worker().emit({ type: "progress", id: req.id, stage: "checking", loaded: 10, total: 10 });
    expect(screen.getByText("Parsing and checking h.jsonl")).toBeTruthy();
    v.worker().emit({ type: "result", id: req.id, result: result() });
    expect(v.state()).toBe("anomalies");
    expect(screen.getByText(/1 anomaly found in h\.jsonl/)).toBeTruthy();
    const timing = v.container.querySelector(".own-timing");
    expect(timing?.textContent).toBe("Checked in 13 ms in this tab (first check since the checker started).");
    expect(timing?.getAttribute("data-check-ms")).toBe("12.5");
    expect(v.container.querySelectorAll(".ring-edge")).toHaveLength(2);
    fireEvent.click(screen.getByText("1. G-single-predicate"));
    expect(screen.getAllByText("snapshot-isolation", { selector: ".mono" }).length).toBeGreaterThan(0);
  });

  it("shows no anomalies and an exhausted budget", () => {
    const v = mount();
    v.choose("a.jsonl", 1);
    v.worker().emit({ type: "result", id: v.worker().sent[0]?.id ?? 0, result: result({ anomalies: [] }) });
    expect(screen.getByText("No anomalies found")).toBeTruthy();
    v.choose("b.jsonl", 1);
    v.worker().emit({ type: "result", id: v.worker().sent[1]?.id ?? 0, result: result({ budget_exhausted: true }) });
    expect(screen.getByText("Cycle-search budget exhausted")).toBeTruthy();
  });

  it("uses the chosen budget", () => {
    const v = mount();
    const select = v.container.querySelector("select");
    if (select === null) throw new Error("no select");
    fireEvent.change(select, { target: { value: "null" } });
    v.choose("a.jsonl", 1);
    expect(v.worker().sent[0]?.options.stepBudget).toBeNull();
    fireEvent.change(select, { target: { value: "100000" } });
  });

  it("refuses large files, reports malformed lines, limits and unsupported formats", () => {
    const v = mount(100);
    v.choose("big.jsonl", 200);
    expect(screen.getByText("File too large")).toBeTruthy();
    expect(v.worker().sent).toHaveLength(0);
    v.choose("bad.jsonl", 10);
    v.worker().emit({ type: "error", id: v.worker().sent[0]?.id ?? 0, error: { kind: "malformed", line: 3, message: "expected value" } });
    expect(screen.getByText(/bad\.jsonl, line 3:/)).toBeTruthy();
    v.choose("long.jsonl", 10);
    v.worker().emit({ type: "error", id: v.worker().sent[1]?.id ?? 0, error: { kind: "limit", line: 0, message: "too long" } });
    expect(screen.getByText("An input limit was exceeded")).toBeTruthy();
    v.choose("h.edn", 10);
    v.worker().emit({ type: "error", id: v.worker().sent[2]?.id ?? 0, error: { kind: "unsupported", line: 1, message: "Elle" } });
    expect(screen.getByText("Format not supported yet")).toBeTruthy();
  });

  it("cancels a running check and respawns the worker", () => {
    const v = mount();
    v.choose("slow.jsonl", 10);
    fireEvent.click(screen.getByText("Cancel"));
    expect(v.workers[0]?.terminated).toBe(true);
    expect(v.workers).toHaveLength(2);
    expect(v.state()).toBe("empty");
    expect(currentToasts().some((t) => t.text === "Check cancelled")).toBe(true);
  });

  it("shows WASM unavailable, and treats a crash before ready as unavailable", () => {
    const v = mount();
    v.worker().emit({ type: "wasm-unavailable", message: "no module" });
    expect(screen.getByText("WASM unavailable")).toBeTruthy();
    expect(screen.getByText("no module")).toBeTruthy();
    const w = mount();
    w.worker().onerror?.(new ErrorEvent("error", { message: "boom" }));
    expect(w.state()).toBe("wasm-unavailable");
  });

  it("reports a crash during a check as an error", () => {
    const v = mount();
    v.worker().emit(READY);
    v.choose("a.jsonl", 1);
    v.worker().onerror?.(new ErrorEvent("error", { message: "out of memory" }));
    expect(screen.getByText("out of memory")).toBeTruthy();
  });

  it("accepts dropped files", () => {
    const v = mount();
    const zone = v.container.querySelector(".dropzone");
    if (zone === null) throw new Error("no dropzone");
    fireEvent.dragOver(zone);
    expect(zone.classList.contains("is-dragging")).toBe(true);
    fireEvent.dragLeave(zone);
    fireEvent.drop(zone, { dataTransfer: { files: [new File(["x"], "d.jsonl")] } });
    expect(v.state()).toBe("loading");
  });

  it("formats sizes and progress", () => {
    expect(mb(1024 * 1024 * 1.5)).toBe("1.5 MB");
    expect(progressInfo({ kind: "loading", name: "a", size: 3 })).toEqual({ name: "a", stage: "starting", loaded: 0, total: 3 });
  });
});
