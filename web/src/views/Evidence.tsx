/**
 * Evidence strip. Every number comes from a generated file; a missing file
 * shows "not run". Nothing here is computed from the figures.
 */
import { createMemo, createResource, For, type JSX, Match, Show, Switch } from "solid-js";
import { type Check } from "../data/guard";
import { type Loaded, loadData } from "../data/load";
import {
  type Bench,
  benchCheck,
  type Elle,
  elleCheck,
  type Enumeration,
  enumerationCheck,
  type Meta,
  type Planted,
  plantedCheck,
} from "../data/schemas";
import { Card } from "../components/Card";
import { EmptyState } from "../components/EmptyState";
import { Provenance } from "./Provenance";

const fmt = new Intl.NumberFormat("en-US");
export const n = (x: number): string => fmt.format(x);
export const pct = (x: number): string => `${(x * 100).toFixed(1)}%`;

function DataCard<T extends Meta>(props: {
  heading: string;
  file: string;
  check: Check<T>;
  children: (value: T) => JSX.Element;
}): JSX.Element {
  const [data] = createResource<Loaded<T>>(() => loadData(props.file, props.check));
  return (
    <Card heading={props.heading} level={2} class="evidence-card">
      <Switch fallback={<EmptyState title="Loading" />}>
        <Match when={data()?.status === "missing"}>
          <EmptyState title="Not run">
            <p>
              <code>{props.file}</code> is not in this build.
            </p>
          </EmptyState>
        </Match>
        <Match when={(() => { const d = data(); return d?.status === "invalid" ? d : null; })()}>
          {(d) => (
            <EmptyState title="File not valid" tone="bad" role="alert">
              <p class="mono small">{d().error}</p>
            </EmptyState>
          )}
        </Match>
        <Match when={(() => { const d = data(); return d?.status === "ok" ? d.value : null; })()}>
          {(v) => (
            <>
              {props.children(v())}
              <Provenance meta={v()} />
            </>
          )}
        </Match>
      </Switch>
    </Card>
  );
}

export function SoundnessBody(props: { e: Enumeration }): JSX.Element {
  return (
    <>
      <p class="small muted">False positives are checker reports the brute-force oracle refuted.</p>
      <table class="data-table">
        <caption class="sr-only">Soundness enumeration by family</caption>
        <thead>
          <tr>
            <th scope="col">Family</th>
            <th scope="col">Histories</th>
            <th scope="col">False positives</th>
          </tr>
        </thead>
        <tbody>
          <For each={props.e.families}>
            {(f) => (
              <tr>
                <th scope="row">{f.family}</th>
                <td class="tabular">{n(f.histories)}</td>
                <td class="tabular">{n(f.false_positives)}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <Show when={props.e.bounds.length > 0}>
        <p class="small muted">
          Bounds:{" "}
          <For each={props.e.bounds}>
            {(b, i) => (
              <>
                {i() > 0 ? ", " : ""}
                {b.name} {n(b.value)}
              </>
            )}
          </For>
        </p>
      </Show>
    </>
  );
}

export function CompletenessBody(props: { e: Enumeration }): JSX.Element {
  return (
    <table class="data-table">
      <caption class="sr-only">Completeness by family</caption>
      <thead>
        <tr>
          <th scope="col">Family</th>
          <th scope="col">Oracle inconsistent</th>
          <th scope="col">Reported</th>
          <th scope="col">Completeness</th>
        </tr>
      </thead>
      <tbody>
        <For each={props.e.families}>
          {(f) => (
            <tr>
              <th scope="row">{f.family}</th>
              <td class="tabular">{n(f.oracle_inconsistent)}</td>
              <td class="tabular">{n(f.reported)}</td>
              <td class="tabular">
                <Show when={f.completeness !== null} fallback="not computed">
                  <span class="meter" aria-hidden="true">
                    <span class="meter-fill" style={{ width: pct(f.completeness ?? 0) }} />
                  </span>
                  {pct(f.completeness ?? 0)}
                </Show>
              </td>
            </tr>
          )}
        </For>
      </tbody>
    </table>
  );
}

const PLANTED_TEXT = { detected: "detected", missed: "missed", "not-run": "not run" } as const;

export function PlantedBody(props: { p: Planted }): JSX.Element {
  return (
    <div class="table-scroll">
      <table class="data-table">
        <caption class="sr-only">Planted bug detection per checker</caption>
        <thead>
          <tr>
            <th scope="col">Planted bug</th>
            <For each={props.p.checkers}>{(c) => <th scope="col">{c}</th>}</For>
          </tr>
        </thead>
        <tbody>
          <For each={props.p.bugs}>
            {(b) => (
              <tr>
                <th scope="row" title={b.description}>
                  {b.id}
                </th>
                <For each={props.p.checkers}>
                  {(c) => {
                    const r = b.results[c] ?? "not-run";
                    return <td class={`result is-${r}`}>{PLANTED_TEXT[r]}</td>;
                  }}
                </For>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}

export function ElleBody(props: { e: Elle }): JSX.Element {
  return (
    <table class="data-table">
      <caption class="sr-only">Agreement with Elle by family</caption>
      <thead>
        <tr>
          <th scope="col">Family</th>
          <th scope="col">Histories</th>
          <th scope="col">Agree</th>
          <th scope="col">Only Anomaly</th>
          <th scope="col">Only Elle</th>
        </tr>
      </thead>
      <tbody>
        <For each={props.e.rows}>
          {(r) => (
            <tr>
              <th scope="row">{r.family}</th>
              <td class="tabular">{n(r.histories)}</td>
              <td class="tabular">{n(r.agree)}</td>
              <td class="tabular">{n(r.anomaly_only)}</td>
              <td class="tabular">{n(r.elle_only)}</td>
            </tr>
          )}
        </For>
      </tbody>
    </table>
  );
}

export function BenchBody(props: { b: Bench }): JSX.Element {
  const workloads = createMemo(() => [...new Set(props.b.rows.map((r) => r.workload))]);
  const max = createMemo(() => Math.max(1, ...props.b.rows.map((r) => r.ops_per_sec ?? 0)));
  return (
    <>
      <For each={workloads()}>
        {(w) => (
          <figure class="bars">
            <figcaption class="small">
              {w}: operations per second (longer is faster)
            </figcaption>
            <ul class="bar-list">
              <For each={props.b.rows.filter((r) => r.workload === w)}>
                {(r) => (
                  <li class="bar-row">
                    <span class="bar-name">{r.checker}</span>
                    <span class="bar-track" aria-hidden="true">
                      <span class="bar-fill" style={{ width: `${((r.ops_per_sec ?? 0) / max()) * 100}%` }} />
                    </span>
                    <span class="bar-value tabular">
                      {r.ops_per_sec === null ? "no time recorded (not run or did not finish)" : `${n(Math.round(r.ops_per_sec))} ops/s`}
                    </span>
                  </li>
                )}
              </For>
            </ul>
          </figure>
        )}
      </For>
      <p class="small muted">Machine: {props.b.machine}</p>
    </>
  );
}

export default function EvidenceView(): JSX.Element {
  return (
    <div class="view-page">
      <div class="evidence-intro">
        <h1 class="page-title">Evidence</h1>
        <p class="muted">Every figure on this page is read from a generated file named under it.</p>
      </div>
      <div class="evidence-strip">
        <DataCard heading="Soundness enumeration" file="enumeration.json" check={enumerationCheck}>
          {(e) => <SoundnessBody e={e} />}
        </DataCard>
        <DataCard heading="Completeness" file="enumeration.json" check={enumerationCheck}>
          {(e) => <CompletenessBody e={e} />}
        </DataCard>
        <DataCard heading="Planted bugs" file="planted.json" check={plantedCheck}>
          {(p) => <PlantedBody p={p} />}
        </DataCard>
        <DataCard heading="Agreement with Elle" file="elle.json" check={elleCheck}>
          {(e) => <ElleBody e={e} />}
        </DataCard>
        <DataCard heading="Throughput per checker" file="bench.json" check={benchCheck}>
          {(b) => <BenchBody b={b} />}
        </DataCard>
      </div>
    </div>
  );
}
