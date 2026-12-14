/** Ring, timeline and narration for one anomaly, sharing one edge selection. */
import { type JSX, Show } from "solid-js";
import type { Anomaly, Op } from "../gen/types";
import { EmptyState } from "../components/EmptyState";
import { EdgeLegend, Ring } from "./Ring";
import { Narration } from "./Narration";
import { Timeline } from "./Timeline";

export interface CycleViewerProps {
  anomaly: Anomaly;
  tables: readonly string[];
  ops: ReadonlyMap<number, Op>;
  selected: number;
  onSelect: (index: number) => void;
  onOpenRibbon?: (index: number) => void;
  /** Title row content above the ring (scenario title, class chip). */
  head: JSX.Element;
}

export function className(a: Anomaly): string {
  return a.class.kind === "cycle" ? a.name || a.class.base : a.name || a.class.which;
}

export function CycleViewer(props: CycleViewerProps): JSX.Element {
  return (
    <div class="viewer">
      <section class="viewer-ring" aria-labelledby="ring-title">
        <header class="viewer-head">
          {props.head}
          <EdgeLegend />
        </header>
        <h2 id="ring-title" class="sr-only">
          Witness cycle
        </h2>
        <Show
          when={props.anomaly.edges.length > 0}
          fallback={
            <EmptyState title={`${className(props.anomaly)} is not a cycle`}>
              <p>{props.anomaly.detail || "The checker gave no further detail."}</p>
            </EmptyState>
          }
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
        <Timeline txns={props.anomaly.txns} ops={props.ops} edge={props.anomaly.edges[props.selected]} />
      </div>
      <aside class="viewer-narration">
        <Show
          when={props.anomaly.edges.length > 0}
          fallback={
            <EmptyState title="No edges to narrate">
              <p>{props.anomaly.detail}</p>
            </EmptyState>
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
