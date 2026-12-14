/**
 * Shared explorer state: the scenario index, the selected scenario and
 * anomaly, and the selected edge. The explorer and the predicate ribbon
 * read the same selection.
 */
import { createMemo, createResource, createSignal } from "solid-js";
import type { Anomaly, Op } from "../gen/types";
import { type Loaded, loadData } from "../data/load";
import { type Scenario, type ScenarioIndex, scenarioCheck, scenarioIndexCheck } from "../data/schemas";
import { excerpt, referencedOps } from "../history/ops";

export interface CycleView {
  anomaly: Anomaly;
  tables: string[];
  ops: Map<number, Op>;
}

/** Pick the featured anomaly: the requested id, else the first. */
export function featured(scenario: Scenario, id: number | null): Anomaly | null {
  const list = scenario.report.anomalies;
  const want = id ?? scenario.anomaly;
  return list.find((a) => a.id === want) ?? list[0] ?? null;
}

export function cycleView(scenario: Scenario, anomaly: Anomaly): CycleView {
  const ex = excerpt(scenario.history, referencedOps(anomaly));
  return { anomaly, tables: ex.header?.tables ?? [], ops: ex.ops };
}

export function createExplorerState() {
  const [index] = createResource<Loaded<ScenarioIndex>>(() => loadData("scenarios/index.json", scenarioIndexCheck));
  const [chosen, setChosen] = createSignal<string | null>(null);
  const [anomalyId, setAnomalyId] = createSignal<number | null>(null);
  const [edge, setEdge] = createSignal(0);

  const scenarioMeta = createMemo(() => {
    const idx = index();
    if (idx?.status !== "ok") return null;
    const list = idx.value.scenarios;
    const want = chosen();
    return list.find((s) => s.id === want) ?? list[0] ?? null;
  });

  const [scenario] = createResource(
    () => scenarioMeta()?.file,
    (file) => loadData(`scenarios/${file}`, scenarioCheck),
  );

  const cycle = createMemo<CycleView | null>(() => {
    const s = scenario();
    if (s?.status !== "ok") return null;
    const a = featured(s.value, anomalyId());
    return a === null ? null : cycleView(s.value, a);
  });

  return {
    index,
    scenarioMeta,
    scenario,
    cycle,
    edge,
    selectScenario: (id: string): void => {
      setChosen(id);
      setAnomalyId(null);
      setEdge(0);
    },
    selectAnomaly: (id: number): void => {
      setAnomalyId(id);
      setEdge(0);
    },
    selectEdge: (i: number): void => {
      setEdge(i);
    },
  };
}

export type ExplorerState = ReturnType<typeof createExplorerState>;
