/**
 * Check your own history: pick or drop a file; the worker reads it in
 * chunks and runs the WASM checker. Nothing is uploaded anywhere.
 */
import { createMemo, createSignal, For, type JSX, Match, onCleanup, onMount, Show, Switch } from "solid-js";
import type { Op } from "../gen/types";
import { Button } from "../components/Button";
import { Card } from "../components/Card";
import { Chip } from "../components/Chip";
import { EmptyState } from "../components/EmptyState";
import { toast } from "../components/Toast";
import { Tooltip } from "../components/Tooltip";
import { Verdicts } from "../components/Verdicts";
import { className, CycleViewer } from "../explorer/CycleViewer";
import { HistoryTimeline } from "../explorer/HistoryTimeline";
import { CheckClient, type ClientEvent, sharedChecker, type WorkerFactory } from "../worker/client";
import { type CheckResult, DEFAULT_MAX_BYTES } from "../worker/protocol";
import { BUSY, type CheckEvent, type CheckState, reduce } from "./checkState";
import { CheckerStatus, TimingLine } from "./CheckTiming";

export const BUDGETS: readonly { label: string; value: number | null }[] = [
  { label: "100,000 steps", value: 100_000 },
  { label: "1,000,000 steps", value: 1_000_000 },
  { label: "10,000,000 steps", value: 10_000_000 },
  { label: "No limit", value: null },
];

export function mb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export interface CheckOwnProps {
  workerFactory?: WorkerFactory;
  maxBytes?: number;
}

function Anomalies(props: { result: CheckResult; source: Blob | null }): JSX.Element {
  const [pick, setPick] = createSignal(0);
  const [edge, setEdge] = createSignal(0);
  const ops = createMemo(() => new Map<number, Op>(props.result.ops.map((o) => [o.index, o])));
  const list = () => props.result.report.anomalies;
  const current = () => list()[pick()] ?? list()[0];
  return (
    <div class="own-anomalies">
      <div class="chip-row" role="group" aria-label="Anomalies found">
        <For each={list()}>
          {(a, i) => (
            <Chip
              pressed={pick() === i()}
              onClick={() => {
                setPick(i());
                setEdge(0);
              }}
            >
              {`${i() + 1}. ${className(a)}`}
            </Chip>
          )}
        </For>
      </div>
      <Show when={current()}>
        {(a) => (
          <CycleViewer
            anomaly={a()}
            tables={props.result.tables}
            ops={ops()}
            selected={edge()}
            onSelect={setEdge}
            history={props.source}
            head={
              <div class="scenario-title-row">
                <h2 class="scenario-title">Anomaly {pick() + 1}</h2>
                <Chip tone="bad">{className(a())}</Chip>
              </div>
            }
          />
        )}
      </Show>
    </div>
  );
}

export interface ProgressInfo {
  name: string;
  stage: "starting" | "reading" | "checking";
  loaded: number;
  total: number;
}

export function progressInfo(s: Extract<CheckState, { kind: "progress" | "loading" }>): ProgressInfo {
  return s.kind === "loading"
    ? { name: s.name, stage: "starting", loaded: 0, total: s.size }
    : { name: s.name, stage: s.stage, loaded: s.loaded, total: s.total };
}

function Progress(props: { info: ProgressInfo }): JSX.Element {
  const p = () => props.info;
  return (
    <div class="progress-block" role="status">
      <p class="progress-label">
        <Switch fallback={<>Starting the checker for {p().name}</>}>
          <Match when={p().stage === "reading"}>
            Reading {p().name}: {mb(p().loaded)} of {mb(p().total)}
          </Match>
          <Match when={p().stage === "checking"}>Parsing and checking {p().name}</Match>
        </Switch>
      </p>
      <Show
        when={p().stage === "reading"}
        fallback={<progress class="progress" aria-label="Checking, no progress estimate available" />}
      >
        <progress class="progress" max={Math.max(1, p().total)} value={p().loaded} aria-label="Reading progress" />
      </Show>
    </div>
  );
}

export default function CheckOwnView(props: CheckOwnProps): JSX.Element {
  const cap = (): number => props.maxBytes ?? DEFAULT_MAX_BYTES;
  const [state, setState] = createSignal<CheckState>({ kind: "empty" });
  const [budget, setBudget] = createSignal<number | null>(1_000_000);
  const [dragging, setDragging] = createSignal(false);
  const [workerReady, setWorkerReady] = createSignal(false);
  const [startup, setStartup] = createSignal<Extract<ClientEvent, { type: "ready" }> | null>(null);
  const [file, setFile] = createSignal<Blob | null>(null);
  const send = (e: CheckEvent): void => {
    setState((s) => reduce(s, e));
  };
  let client: CheckClient | undefined;
  let input: HTMLInputElement | undefined;

  const onEvent = (e: ClientEvent): void => {
    switch (e.type) {
      case "ready":
        setWorkerReady(true);
        setStartup(e);
        return;
      case "wasm-unavailable":
        send({ type: "wasm-unavailable", message: e.message });
        return;
      case "crashed":
        if (!workerReady()) send({ type: "wasm-unavailable", message: e.message });
        else send({ type: "error", error: { kind: "internal", line: 0, message: e.message } });
        return;
      case "progress":
        send({ type: "progress", stage: e.stage, loaded: e.loaded, total: e.total });
        return;
      case "result":
        send({ type: "result", result: e.result });
        return;
      case "error":
        send({ type: "error", error: e.error });
        return;
    }
  };

  // Tests pass their own worker factory; the app shares one checker, started at idle time.
  const own = props.workerFactory !== undefined;
  let unsubscribe: (() => void) | undefined;
  onMount(() => {
    client = own ? new CheckClient(props.workerFactory) : sharedChecker();
    unsubscribe = client.subscribe(onEvent);
  });
  onCleanup(() => {
    unsubscribe?.();
    if (own) client?.dispose();
    else if (client?.busy === true) client.cancel();
  });

  const start = (file: File): void => {
    send({ type: "select", name: file.name, size: file.size, cap: cap() });
    if (state().kind !== "loading") return;
    setFile(file);
    client?.check(file, { maxBytes: cap(), stepBudget: budget() });
  };
  const cancel = (): void => {
    setWorkerReady(false);
    setStartup(null);
    client?.cancel();
    send({ type: "cancel" });
    toast("Check cancelled");
  };
  const busy = (): boolean => BUSY.has(state().kind);

  return (
    <div class="view-page own">
      <Card heading="Check your own history">
        <p class="own-privacy">
          Your file is read and checked inside this browser tab by the same checker the command line uses, compiled to
          WebAssembly. Nothing leaves the browser.
        </p>
        <Show when={state().kind !== "wasm-unavailable"}>
          <div class="own-controls">
            <label
              class="dropzone"
              classList={{ "is-dragging": dragging(), "is-disabled": busy() }}
              onDragOver={(e) => {
                e.preventDefault();
                setDragging(true);
              }}
              onDragLeave={() => setDragging(false)}
              onDrop={(e) => {
                e.preventDefault();
                setDragging(false);
                const file = e.dataTransfer?.files[0];
                if (file !== undefined && !busy()) start(file);
              }}
            >
              <input
                ref={input}
                type="file"
                class="sr-only"
                accept=".jsonl,.json,.edn,.txt,application/json,text/plain"
                disabled={busy()}
                onChange={(e) => {
                  const file = e.currentTarget.files?.[0];
                  if (file !== undefined) start(file);
                  e.currentTarget.value = "";
                }}
              />
              <span class="dropzone-title">Drop a history file here, or choose one</span>
              <span class="dropzone-sub">
                Anomaly JSONL. Elle EDN and elle-cli JSON are recognised. Size cap {mb(cap())}.
              </span>
            </label>
            <div class="own-options">
              <label class="field">
                <span class="field-label">
                  Cycle-search budget{" "}
                  <Tooltip text="The checker stops searching for cycles after this many steps and says so. The browser build counts steps because it has no clock.">
                    <span class="hint" tabIndex={0} aria-label="About the budget">
                      ?
                    </span>
                  </Tooltip>
                </span>
                <select
                  class="select"
                  disabled={busy()}
                  value={String(budget())}
                  onChange={(e) => {
                    const v = e.currentTarget.value;
                    setBudget(v === "null" ? null : Number(v));
                  }}
                >
                  <For each={BUDGETS}>{(b) => <option value={String(b.value)}>{b.label}</option>}</For>
                </select>
              </label>
              <CheckerStatus ready={startup()} />
              <Show when={busy()}>
                <Button variant="secondary" onClick={cancel}>
                  Cancel
                </Button>
              </Show>
            </div>
          </div>
        </Show>
        <div class="own-status" data-state={state().kind}>
          <Switch>
            <Match when={state().kind === "empty"}>
              <EmptyState title="No file checked yet">
                <p>Choose a history to see its verdicts, anomalies and witness cycles.</p>
              </EmptyState>
            </Match>
            <Match when={(() => { const s = state(); return s.kind === "loading" || s.kind === "progress" ? s : null; })()}>
              {(s) => <Progress info={progressInfo(s())} />}
            </Match>
            <Match when={(() => { const s = state(); return s.kind === "too-large" ? s : null; })()}>
              {(s) => (
                <EmptyState title="File too large" tone="warn" role="alert">
                  <p>
                    {s().name} is {mb(s().size)}
                    {s().cap === null ? "" : `; the cap is ${mb(s().cap ?? 0)}`}. Use the command line for large
                    histories.
                  </p>
                </EmptyState>
              )}
            </Match>
            <Match when={(() => { const s = state(); return s.kind === "malformed" || s.kind === "limit" ? s : null; })()}>
              {(s) => (
                <EmptyState
                  title={s().kind === "limit" ? "An input limit was exceeded" : "This file is not a valid history"}
                  tone="bad"
                  role="alert"
                >
                  <p>
                    <Show when={s().line > 0} fallback={<>In {s().name}: </>}>
                      {s().name}, line {s().line}:{" "}
                    </Show>
                    <span class="mono">{s().message}</span>
                  </p>
                </EmptyState>
              )}
            </Match>
            <Match when={(() => { const s = state(); return s.kind === "unsupported" ? s : null; })()}>
              {(s) => (
                <EmptyState title="Format not supported yet" tone="warn" role="alert">
                  <p>{s().message}</p>
                </EmptyState>
              )}
            </Match>
            <Match when={(() => { const s = state(); return s.kind === "wasm-unavailable" ? s : null; })()}>
              {(s) => (
                <EmptyState title="WASM unavailable" tone="bad" role="alert">
                  <p>The in-browser checker could not start, so files cannot be checked on this page.</p>
                  <p class="mono small">{s().message}</p>
                </EmptyState>
              )}
            </Match>
            <Match when={(() => { const s = state(); return s.kind === "no-anomalies" ? s : null; })()}>
              {(s) => (
                <div class="own-result">
                  <EmptyState title="No anomalies found">
                    <p>
                      The checker found no anomalies in {s().name}. Verdicts per model are below; "unknown" means the
                      checker could not decide.
                    </p>
                  </EmptyState>
                  <TimingLine timing={s().result.timing} report={s().result.report} />
                  <Verdicts report={s().result.report} />
                  <div class="history-panel">
                    <HistoryTimeline source={file()} txns={[]} ops={new Map()} edge={undefined} />
                  </div>
                </div>
              )}
            </Match>
            <Match when={(() => { const s = state(); return s.kind === "anomalies" || s.kind === "budget-exhausted" ? s : null; })()}>
              {(s) => (
                <div class="own-result">
                  <Show when={s().kind === "budget-exhausted"}>
                    <EmptyState title="Cycle-search budget exhausted" tone="warn">
                      <p>
                        The search stopped before it finished, so more anomalies may exist. Raise the budget and check
                        again, or use the command line.
                      </p>
                    </EmptyState>
                  </Show>
                  <Show when={s().result.report.anomalies.length > 0}>
                    <p class="own-summary">
                      {s().result.report.anomalies.length === 1 ? "1 anomaly" : `${s().result.report.anomalies.length} anomalies`}{" "}
                      found in {s().name}
                      <Show when={s().result.report.weakest_ruled_out}>
                        {(w) => (
                          <>
                            ; weakest model ruled out: <span class="mono">{w()}</span>
                          </>
                        )}
                      </Show>
                    </p>
                  </Show>
                  <TimingLine timing={s().result.timing} report={s().result.report} />
                  <Verdicts report={s().result.report} />
                  <Show when={s().result.report.anomalies.length > 0}>
                    <Anomalies result={s().result} source={file()} />
                  </Show>
                </div>
              )}
            </Match>
          </Switch>
        </div>
      </Card>
    </div>
  );
}
