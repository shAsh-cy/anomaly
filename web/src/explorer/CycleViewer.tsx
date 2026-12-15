/** Ring, timeline and narration for one anomaly, sharing one edge selection. */
import { For, type JSX, Show } from "solid-js";
import type { Anomaly, Op, TxnRef } from "../gen/types";
import { EdgeLegend, Ring } from "./Ring";
import { mopText, txnMops } from "./mops";
import { txnName } from "./narrate";
import { Narration } from "./Narration";
import { HistoryTimeline } from "./HistoryTimeline";

export interface CycleViewerProps {
  anomaly: Anomaly;
  tables: readonly string[];
  ops: ReadonlyMap<number, Op>;
  selected: number;
  onSelect: (index: number) => void;
  onOpenRibbon?: (index: number) => void;
  /** Title row content above the ring (scenario title, class chip). */
  head: JSX.Element;
  /** The whole history, for the overview strip; omitted shows the anomaly's transactions only. */
  history?: Blob | string | null;
}

export function className(a: Anomaly): string {
  return a.class.kind === "cycle" ? a.name || a.class.base : a.name || a.class.which;
}

/** The transactions of an anomaly that is not a cycle, with their operations. */
function TxnCards(props: { anomaly: Anomaly; ops: ReadonlyMap<number, Op> }): JSX.Element {
  const lines = (t: TxnRef): string[] => {
    const done = t.complete === null ? undefined : props.ops.get(t.complete);
    return txnMops(props.ops.get(t.invoke), done).map(mopText);
  };
  return (
    <div class="txn-cards">
      <p class="muted small">
        {className(props.anomaly)} is not a cycle: there are no dependency edges to draw. The transactions it involves:
      </p>
      <ul class="txn-card-list">
        <For each={props.anomaly.txns}>
          {(t) => (
            <li class="txn-card">
              <p class="txn-card-title">
                {txnName(t.txn)}{" "}
                <span class="txn-card-meta">
                  p{t.process} s{t.session}
                  {t.complete === null ? ", no completion" : `, ${props.ops.get(t.complete)?.type ?? "completion not loaded"}`}
                </span>
              </p>
              <ul class="txn-card-ops mono">
                <For each={lines(t)}>{(l) => <li>{l}</li>}</For>
              </ul>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}

export function CycleViewer(props: CycleViewerProps): JSX.Element {
  return (
    <div class="viewer">
      <section class="viewer-ring" aria-labelledby="ring-title">
        <header class="viewer-head">
          {props.head}
          <Show when={props.anomaly.edges.length > 0}>
            <EdgeLegend />
          </Show>
        </header>
        <h2 id="ring-title" class="sr-only">
          Witness cycle
        </h2>
        <Show
          when={props.anomaly.edges.length > 0}
          fallback={<TxnCards anomaly={props.anomaly} ops={props.ops} />}
        >
          <Ring
            txns={props.anomaly.txns}
            edges={props.anomaly.edges}
            ops={props.ops}
            selected={props.selected}
            onSelect={props.onSelect}
          />
        </Show>
      </section>
      <div class="viewer-timeline">
        <HistoryTimeline
          source={props.history ?? null}
          txns={props.anomaly.txns}
          ops={props.ops}
          edge={props.anomaly.edges[props.selected]}
        />
      </div>
      <aside class="viewer-narration">
        <Show
          when={props.anomaly.edges.length > 0}
          fallback={
            <section class="narration" aria-labelledby="narration-title">
              <header class="panel-head">
                <h2 id="narration-title" class="panel-title">
                  Why this is an anomaly
                </h2>
              </header>
              <p class="step-text">{props.anomaly.detail || "The checker gave no further detail."}</p>
            </section>
          }
        >
          <Narration
            edges={props.anomaly.edges}
            tables={props.tables}
            selected={props.selected}
            onSelect={props.onSelect}
            onOpenRibbon={props.onOpenRibbon}
          />
        </Show>
      </aside>
    </div>
  );
}
