/**
 * Predicate ribbon: for a predicate edge, the row's versions in order, which
 * of them match the predicate, the candidate interval the read must have
 * seen, the observed version and the bound the edge came from.
 */
import { createMemo, For, type JSX, Show } from "solid-js";
import type { WitnessEdge } from "../gen/types";
import type { ExplorerState } from "../app/scenarios";
import { Card } from "../components/Card";
import { Chip } from "../components/Chip";
import { EmptyState } from "../components/EmptyState";
import { narrateEdge, predText, tableName, txnName } from "../explorer/narrate";
import { isPredicateEdge, ribbon, type RibbonCell } from "./ribbon";

export interface RibbonViewProps {
  state: ExplorerState;
  onBack: () => void;
}

const BOUND_TEXT: Record<"H4-lo" | "H4-hi", string> = {
  "H4-lo": "H4-lo: the earliest candidate; its writer precedes the reader",
  "H4-hi": "H4-hi: the version after the latest candidate; the reader precedes its writer",
};

function matchClass(c: RibbonCell): string {
  return c.match === "matches" ? "is-match" : c.match === "does not match" ? "is-nomatch" : "is-unknown";
}

export function RibbonGrid(props: { edge: WitnessEdge; tables: readonly string[] }): JSX.Element {
  const r = createMemo(() => ribbon(props.edge.proof));
  const p = () => props.edge.proof;
  const step = createMemo(() => narrateEdge(props.edge, 0, { tables: props.tables }));
  const span = (c: RibbonCell): boolean => c.candidate;
  return (
    <div class="ribbon">
      <p class="ribbon-lede">{step().sentences.join(" ")}</p>
      <div class="ribbon-scroll">
        <table class="ribbon-table">
          <caption class="sr-only">
            Versions of row {p().row ?? "unknown"} in {tableName(p().tbl, { tables: props.tables })}, in version order,
            against {predText(p().pred)}
          </caption>
          <thead>
            <tr>
              <th scope="row">Version</th>
              <For each={r().cells}>
                {(c) => (
                  <th scope="col" class="ribbon-version mono">
                    {c.name}
                  </th>
                )}
              </For>
            </tr>
          </thead>
          <tbody>
            <tr>
              <th scope="row">attr</th>
              <For each={r().cells}>{(c) => <td class="mono">{c.attr ?? "unknown"}</td>}</For>
            </tr>
            <tr>
              <th scope="row">{predText(p().pred)}</th>
              <For each={r().cells}>
                {(c) => (
                  <td class={`ribbon-match ${matchClass(c)}`}>
                    <span>{c.match}</span>
                  </td>
                )}
              </For>
            </tr>
            <tr>
              <th scope="row">Written by</th>
              <For each={r().cells}>{(c) => <td class="mono">{c.writer === null ? "none" : txnName(c.writer)}</td>}</For>
            </tr>
            <tr>
              <th scope="row">Candidate interval</th>
              <For each={r().cells}>
                {(c, i) => (
                  <td
                    class="ribbon-interval"
                    classList={{
                      "is-in": span(c),
                      "is-start": span(c) && !(r().cells[i() - 1]?.candidate ?? false),
                      "is-end": span(c) && !(r().cells[i() + 1]?.candidate ?? false),
                    }}
                  >
                    <span class={span(c) ? "" : "sr-only"}>{span(c) ? "candidate" : "not a candidate"}</span>
                  </td>
                )}
              </For>
            </tr>
            <tr>
              <th scope="row">Observed</th>
              <Show
                when={p().observed !== null}
                fallback={
                  <td colSpan={r().cells.length} class="ribbon-note">
                    no version: the read did not observe this row
                  </td>
                }
              >
                <For each={r().cells}>
                  {(c) => <td>{c.observed ? <Chip tone="accent">observed</Chip> : <span class="sr-only">no</span>}</td>}
                </For>
              </Show>
            </tr>
            <tr>
              <th scope="row">Bound</th>
              <For each={r().cells}>
                {(c) => (
                  <td>
                    <Show when={c.bound} fallback={<span class="sr-only">none</span>}>
                      {(b) => <Chip tone="warn">{b()}</Chip>}
                    </Show>
                  </td>
                )}
              </For>
            </tr>
          </tbody>
        </table>
      </div>
      <dl class="ribbon-key">
        <div>
          <dt>
            <span class="swatch is-match" aria-hidden="true" /> matches
          </dt>
          <dd>the version satisfies {predText(p().pred)}</dd>
        </div>
        <div>
          <dt>
            <span class="swatch is-nomatch" aria-hidden="true" /> does not match
          </dt>
          <dd>absent, tombstone, or attr outside the predicate</dd>
        </div>
        <div>
          <dt>
            <span class="swatch is-interval" aria-hidden="true" /> candidate interval
          </dt>
          <dd>
            {p().candidates === null
              ? "none in this proof"
              : "the versions the read could have seen, given that it did not return the row"}
          </dd>
        </div>
        <Show when={r().boundIndex !== null && (p().rule === "H4-lo" || p().rule === "H4-hi")}>
          <div>
            <dt>bound</dt>
            <dd>{p().rule === "H4-lo" ? BOUND_TEXT["H4-lo"] : BOUND_TEXT["H4-hi"]}</dd>
          </div>
        </Show>
      </dl>
    </div>
  );
}

export default function RibbonView(props: RibbonViewProps): JSX.Element {
  const s = props.state;
  const cycle = () => s.cycle();
  const predicateEdges = createMemo(() =>
    (cycle()?.anomaly.edges ?? []).map((e, i) => ({ e, i })).filter((x) => isPredicateEdge(x.e)),
  );
  const shown = createMemo(() => {
    const list = predicateEdges();
    return list.find((x) => x.i === s.edge()) ?? list[0] ?? null;
  });
  return (
    <div class="view-page">
      <Show
        when={cycle()}
        fallback={
          <EmptyState title="No scenario selected">
            <p>Open a scenario in the explorer, then select a predicate edge.</p>
          </EmptyState>
        }
      >
        {(c) => (
          <Show
            when={shown()}
            fallback={
              <EmptyState title="This anomaly has no predicate edges">
                <p>The predicate ribbon explains edges inferred from predicate reads. Pick another scenario.</p>
              </EmptyState>
            }
          >
            {(x) => (
              <Card
                heading={`Predicate ribbon: ${txnName(x().e.from)} ${x().e.kind} ${txnName(x().e.to)}, row ${
                  x().e.proof.row ?? "unknown"
                }`}
                actions={
                  <a
                    href="#/explorer"
                    class="btn btn-ghost btn-sm"
                    onClick={(ev) => {
                      ev.preventDefault();
                      props.onBack();
                    }}
                  >
                    Back to explorer
                  </a>
                }
              >
                <Show when={predicateEdges().length > 1}>
                  <div class="chip-row" role="group" aria-label="Predicate edges">
                    <For each={predicateEdges()}>
                      {(y) => (
                        <Chip pressed={y.i === x().i} onClick={() => {
                            s.selectEdge(y.i);
                          }}>
                          {`${txnName(y.e.from)} ${y.e.kind} ${txnName(y.e.to)}`}
                        </Chip>
                      )}
                    </For>
                  </div>
                </Show>
                <RibbonGrid edge={x().e} tables={c().tables} />
              </Card>
            )}
          </Show>
        )}
      </Show>
    </div>
  );
}
