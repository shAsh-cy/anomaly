/**
 * The timeline panel: the whole-history overview strip above the detailed
 * timeline, sharing one history model. Without a history source only the
 * detailed timeline of the anomaly's transactions is shown.
 */
import { createMemo, type JSX, Show } from "solid-js";
import type { Op, TxnRef, WitnessEdge } from "../gen/types";
import type { Span } from "../overview/brush";
import type { Marker } from "../overview/labels";
import type { TimelineClient } from "../overview/client";
import { createHistoryModel } from "../overview/model";
import { Overview } from "../overview/Overview";
import { txnName } from "./narrate";
import { barsFrom } from "./timeline";
import { Timeline } from "./Timeline";

export interface HistoryTimelineProps {
  /** The whole history as text or a file; null shows the anomaly's transactions only. */
  source: Blob | string | null;
  txns: readonly TxnRef[];
  ops: ReadonlyMap<number, Op>;
  edge: WitnessEdge | undefined;
  /** The timeline worker client; the app's shared one by default. */
  client?: () => TimelineClient;
}

/** Time range of the anomaly's transactions, or null when there is none. */
export function focusOf(txns: readonly TxnRef[], ops: ReadonlyMap<number, Op>): Span | null {
  let lo = Infinity;
  let hi = -Infinity;
  for (const b of barsFrom(txns, ops)) {
    if (b.start === null) continue;
    lo = Math.min(lo, b.start);
    hi = Math.max(hi, b.end ?? b.start);
  }
  return lo === Infinity ? null : { lo, hi };
}

export function markersOf(txns: readonly TxnRef[], ops: ReadonlyMap<number, Op>): Marker[] {
  return barsFrom(txns, ops).flatMap((b) =>
    b.start === null || b.txn === null ? [] : [{ time: b.start, session: b.session, label: txnName(b.txn) }],
  );
}

export function HistoryTimeline(props: HistoryTimelineProps): JSX.Element {
  const focus = createMemo(() => focusOf(props.txns, props.ops), null, {
    equals: (a, b) => a?.lo === b?.lo && a?.hi === b?.hi,
  });
  const markers = createMemo(() => markersOf(props.txns, props.ops));
  const model = createHistoryModel(() => props.source, focus, props.client);
  return (
    <div class="history-timeline">
      <Show when={props.source !== null}>
        <Overview model={model} markers={markers()} focus={focus()} />
      </Show>
      <div class="history-detail">
        <Timeline txns={props.txns} ops={props.ops} edge={props.edge} model={props.source === null ? undefined : model} />
      </div>
    </div>
  );
}
