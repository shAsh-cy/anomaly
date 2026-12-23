/** The explorer: scenario picker, witness ring, timeline and narration. */
import { createEffect, createSignal, For, type JSX, Match, Show, Switch } from "solid-js";
import { EmptyState } from "../components/EmptyState";
import { Chip } from "../components/Chip";
import { Verdicts } from "../components/Verdicts";
import type { ExplorerState } from "../app/scenarios";
import type { Scenario } from "../data/schemas";
import { className, CycleViewer } from "./CycleViewer";
import { HistoryTimeline } from "./HistoryTimeline";

export interface ExplorerProps {
  state: ExplorerState;
  onOpenRibbon: () => void;
}

function Picker(props: { state: ExplorerState }): JSX.Element {
  const list = () => {
    const idx = props.state.index();
    return idx?.status === "ok" ? idx.value.scenarios : [];
  };
  return (
    <nav class="picker" aria-labelledby="picker-title">
      <h2 id="picker-title" class="panel-title">
        Scenarios
      </h2>
      <ul class="picker-list">
        <For each={list()}>
          {(s) => {
            const current = (): boolean => props.state.scenarioMeta()?.id === s.id;
            let el: HTMLButtonElement | undefined;
            createEffect(() => {
              // Keep the current scenario visible in the horizontal picker on phones.
              if (current() && typeof el?.scrollIntoView === "function") el.scrollIntoView({ block: "nearest", inline: "nearest" });
            });
            return (
              <li>
                <button
                  ref={el}
                  type="button"
                  class="picker-item"
                  aria-current={current() ? "true" : undefined}
                  onClick={() => {
                    props.state.selectScenario(s.id);
                  }}
                >
                  <span class="picker-title">{s.title}</span>
                  <span class="picker-summary">{s.summary}</span>
                </button>
              </li>
            );
          }}
        </For>
      </ul>
    </nav>
  );
}

/** Descriptions longer than this start clamped to two lines, with a toggle. */
export const DESC_CLAMP = 160;

function ScenarioHead(props: { scenario: Scenario; state: ExplorerState }): JSX.Element {
  const anomalies = () => props.scenario.report.anomalies;
  const current = () => props.state.cycle()?.anomaly;
  const [open, setOpen] = createSignal(false);
  const long = (): boolean => props.scenario.description.length > DESC_CLAMP;
  return (
    <div class="scenario-head">
      <div class="scenario-title-row">
        <h1 class="scenario-title">{props.scenario.title}</h1>
        <Show when={current()}>{(a) => <Chip tone="bad">{className(a())}</Chip>}</Show>
        <Show when={anomalies().length > 1}>
          <label class="inline-field">
            <span class="sr-only">Anomaly</span>
            <select
              class="select"
              value={current()?.id ?? ""}
              onChange={(e) => {
                props.state.selectAnomaly(Number(e.currentTarget.value));
              }}
            >
              <For each={anomalies()}>
                {(a, i) => (
                  <option value={a.id}>
                    Anomaly {i() + 1} of {anomalies().length}: {className(a)}
                  </option>
                )}
              </For>
            </select>
          </label>
        </Show>
      </div>
      <p class="scenario-desc" classList={{ "is-clamped": long() && !open() }} id={`desc-${props.scenario.id}`}>
        {props.scenario.description}
      </p>
      <Show when={long()}>
        <button
          type="button"
          class="link-button small"
          aria-expanded={open()}
          aria-controls={`desc-${props.scenario.id}`}
          onClick={() => setOpen(!open())}
        >
          {open() ? "Show less" : "Show the full description"}
        </button>
      </Show>
    </div>
  );
}

function Stage(props: ExplorerProps): JSX.Element {
  const s = props.state;
  return (
    <Switch fallback={<EmptyState title="Loading scenario" />}>
      <Match when={s.scenario()?.status === "missing"}>
        <EmptyState title="Scenario file not found" tone="warn">
          <p>The scenario index lists a file that is not in this build.</p>
        </EmptyState>
      </Match>
      <Match when={(() => { const r = s.scenario(); return r?.status === "invalid" ? r : null; })()}>
        {(r) => (
          <EmptyState title="Scenario file is not valid" tone="bad" role="alert">
            <p class="mono small">{r().error}</p>
          </EmptyState>
        )}
      </Match>
      <Match when={(() => { const r = s.scenario(); return r?.status === "ok" && r.value.report.anomalies.length === 0 ? r.value : null; })()}>
        {(sc) => (
          <div class="stage-empty">
            <ScenarioHead scenario={sc()} state={s} />
            <EmptyState title="The checker found no anomalies in this history">
              <p>There is no witness cycle to show. The checker's verdict per model:</p>
              <Verdicts report={sc().report} />
            </EmptyState>
            <div class="history-panel">
              <HistoryTimeline source={sc().history} txns={[]} ops={new Map()} edge={undefined} />
            </div>
          </div>
        )}
      </Match>
      <Match when={(() => { const r = s.scenario(); return r?.status === "ok" ? r.value : null; })()}>
        {(sc) => (
          <Show when={s.cycle()}>
            {(c) => (
              <CycleViewer
                anomaly={c().anomaly}
                tables={c().tables}
                ops={c().ops}
                selected={s.edge()}
                onSelect={s.selectEdge}
                onOpenRibbon={(i) => {
                  s.selectEdge(i);
                  props.onOpenRibbon();
                }}
                head={<ScenarioHead scenario={sc()} state={s} />}
                history={sc().history}
              />
            )}
          </Show>
        )}
      </Match>
    </Switch>
  );
}

export function Explorer(props: ExplorerProps): JSX.Element {
  const s = props.state;
  return (
    <Switch fallback={<EmptyState title="Loading scenarios" />}>
      <Match when={s.index()?.status === "missing"}>
        <EmptyState title="No scenarios in this build">
          <p>
            Scenario files are generated by a committed command into <code>data/scenarios/</code>. None are present, so
            there is nothing to explore yet. You can still check your own history.
          </p>
        </EmptyState>
      </Match>
      <Match when={(() => { const r = s.index(); return r?.status === "invalid" ? r : null; })()}>
        {(r) => (
          <EmptyState title="The scenario index is not valid" tone="bad" role="alert">
            <p class="mono small">{r().error}</p>
          </EmptyState>
        )}
      </Match>
      <Match when={s.index()?.status === "ok" && s.scenarioMeta() === null}>
        <EmptyState title="The scenario index is empty" />
      </Match>
      <Match when={s.index()?.status === "ok"}>
        <div class="explorer">
          <Picker state={s} />
          <Stage {...props} />
        </div>
      </Match>
    </Switch>
  );
}
