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
/** Seconds with three significant digits, as text. */
export const secs = (x: number): string => (x >= 100 ? `${Math.round(x)} s` : `${x.toPrecision(3)} s`);

function DataCard<T extends Meta>(props: {
  heading: string;
  file: string;
  check: Check<T>;
  /** Span the whole strip (wide tables). */
  wide?: boolean;
  children: (value: T) => JSX.Element;
}): JSX.Element {
  const [data] = createResource<Loaded<T>>(() => loadData(props.file, props.check));
  return (
    <Card heading={props.heading} level={2} class={props.wide === true ? "evidence-card is-wide" : "evidence-card"}>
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

/** Bounds grouped by the "preset: " prefix of their names, in file order. */
export function boundGroups(
  bounds: readonly { name: string; value: number }[],
): { group: string; items: { name: string; value: number }[] }[] {
  const groups: { group: string; items: { name: string; value: number }[] }[] = [];
  for (const b of bounds) {
    const at = b.name.indexOf(": ");
    const group = at < 0 ? "" : b.name.slice(0, at);
    const name = at < 0 ? b.name : b.name.slice(at + 2);
    const last = groups[groups.length - 1];
    if (last !== undefined && last.group === group) last.items.push({ name, value: b.value });
    else groups.push({ group, items: [{ name, value: b.value }] });
  }
  return groups;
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
        <details class="bounds">
          <summary class="small">Enumeration bounds ({props.e.bounds.length})</summary>
          <dl class="bounds-list small">
            <For each={boundGroups(props.e.bounds)}>
              {(g) => (
                <div>
                  <dt>{g.group === "" ? "bounds" : g.group}</dt>
                  <dd>
                    <For each={g.items}>
                      {(b, i) => (
                        <>
                          {i() > 0 ? ", " : ""}
                          {b.name} <span class="tabular">{n(b.value)}</span>
                        </>
                      )}
                    </For>
                  </dd>
                </div>
              )}
            </For>
          </dl>
        </details>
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
      <table class="data-table planted">
        <caption class="sr-only">Planted bug detection per checker</caption>
        <thead>
          <tr>
            <th scope="col">Bug</th>
            <th scope="col">Description</th>
            <For each={props.p.checkers}>{(c) => <th scope="col">{c}</th>}</For>
          </tr>
        </thead>
        <tbody>
          <For each={props.p.bugs}>
            {(b) => (
              <tr>
                <th scope="row">{b.id}</th>
                <td class="planted-desc">{b.description}</td>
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

/** The note a generator leaves in parentheses, such as "(Elle not run: ...)". */
export function notRunReason(generatedBy: string): string | null {
  const m = /\(([^()]*not run[^()]*)\)/i.exec(generatedBy);
  if (m === null) return null;
  const text = m[1]?.trim() ?? "";
  return text === "" ? null : `${text.charAt(0).toUpperCase()}${text.slice(1)}${/[.!?]$/.test(text) ? "" : "."}`;
}

export function ElleBody(props: { e: Elle }): JSX.Element {
  return (
    <Show
      when={props.e.rows.length > 0}
      fallback={
        <EmptyState title="Not run">
          <p>
            <code>elle.json</code> has no rows.{" "}
            {notRunReason(props.e.generated_by) ?? "The file gives no reason; its command is below."}
          </p>
        </EmptyState>
      }
    >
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
    </Show>
  );
}

export function BenchBody(props: { b: Bench }): JSX.Element {
  const workloads = createMemo(() => [...new Set(props.b.rows.map((r) => r.workload))]);
  const checkers = createMemo(() => [...new Set(props.b.rows.map((r) => r.checker))]);
  const row = (w: string, c: string): Bench["rows"][number] | undefined =>
    props.b.rows.find((r) => r.workload === w && r.checker === c);
  return (
    <>
      <p class="small muted">
        Operations per second (higher is faster) and wall time per workload. No time recorded means the checker was
        not run or did not finish.
      </p>
      <div class="table-scroll">
        <table class="data-table bench">
          <caption class="sr-only">Throughput per workload and checker</caption>
          <thead>
            <tr>
              <th scope="col">Workload</th>
              <th scope="col" class="num">
                Operations
              </th>
              <For each={checkers()}>
                {(c) => (
                  <th scope="col" class="num">
                    {c}
                  </th>
                )}
              </For>
            </tr>
          </thead>
          <tbody>
            <For each={workloads()}>
              {(w) => (
                <tr>
                  <th scope="row" class="mono">
                    {w}
                  </th>
                  <td class="tabular num">{n(props.b.rows.find((r) => r.workload === w)?.ops ?? 0)}</td>
                  <For each={checkers()}>
                    {(c) => {
                      const r = row(w, c);
                      return (
                        <td class="tabular num">
                          <Show
                            when={r !== undefined && r.ops_per_sec !== null && r.seconds !== null ? r : null}
                            fallback={<span class="muted">{r === undefined ? "" : "no time recorded"}</span>}
                          >
                            {(x) => (
                              <>
                                <span class="bench-rate">{n(Math.round(x().ops_per_sec ?? 0))}/s</span>
                                <span class="bench-time">{secs(x().seconds ?? 0)}</span>
                              </>
                            )}
                          </Show>
                        </td>
                      );
                    }}
                  </For>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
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
        <DataCard heading="Agreement with Elle" file="elle.json" check={elleCheck}>
          {(e) => <ElleBody e={e} />}
        </DataCard>
        <DataCard heading="Planted bugs" file="planted.json" check={plantedCheck} wide>
          {(p) => <PlantedBody p={p} />}
        </DataCard>
        <DataCard heading="Throughput per checker" file="bench.json" check={benchCheck} wide>
          {(b) => <BenchBody b={b} />}
        </DataCard>
      </div>
    </div>
  );
}
