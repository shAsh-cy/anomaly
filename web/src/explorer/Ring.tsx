/**
 * The witness cycle as a ring of transaction cards with labelled edges.
 * Each edge has a colour, a line style and a text label; the legend names
 * all three. Edges are a roving-focus group: arrow keys move the selection.
 */
import { createMemo, For, type JSX, Show } from "solid-js";
import type { Op, TxnRef, WitnessEdge } from "../gen/types";
import { edgeStyle, type EdgeFamily, LEGEND, lineFor, FAMILY_TEXT } from "./edges";
import { layoutRing, ringBox } from "./ring";
import { isNarrow } from "../app/media";
import { mopText, txnMops } from "./mops";
import { txnName } from "./narrate";

export interface RingProps {
  txns: readonly TxnRef[];
  edges: readonly WitnessEdge[];
  ops: ReadonlyMap<number, Op>;
  selected: number;
  onSelect: (index: number) => void;
}

/** Shorten text to `max` characters, marking the cut. */
export function clip(text: string, max: number): string {
  return text.length > max ? `${text.slice(0, Math.max(1, max - 3))}...` : text;
}

export function edgeAria(e: WitnessEdge): string {
  const s = edgeStyle(e);
  return `${txnName(e.from)} ${e.kind} ${txnName(e.to)}, ${e.source}, rule ${e.proof.rule}, ${s.lineName}`;
}

/** Arrow-key handling shared by the ring and the narration list. */
export function nextIndex(key: string, current: number, count: number): number | null {
  if (count === 0) return null;
  switch (key) {
    case "ArrowRight":
    case "ArrowDown":
      return (current + 1) % count;
    case "ArrowLeft":
    case "ArrowUp":
      return (current - 1 + count) % count;
    case "Home":
      return 0;
    case "End":
      return count - 1;
    default:
      return null;
  }
}

export function Ring(props: RingProps): JSX.Element {
  const positions = createMemo(() => new Map(props.txns.map((t, i) => [t.txn, i])));
  const box = createMemo(() => ringBox(props.txns.length, isNarrow()));
  const layout = createMemo(() =>
    layoutRing(
      props.txns.length,
      props.edges.map((e) => ({ from: positions().get(e.from) ?? -1, to: positions().get(e.to) ?? -1 })),
      box(),
    ),
  );
  const edgeRefs: SVGGElement[] = [];
  const onKey = (e: KeyboardEvent, i: number): void => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      props.onSelect(i);
      return;
    }
    const next = nextIndex(e.key, i, props.edges.length);
    if (next === null) return;
    e.preventDefault();
    props.onSelect(next);
    edgeRefs[next]?.focus();
  };

  return (
    <figure class="ring">
      <figcaption class="sr-only">
        Witness cycle of {props.txns.length} transactions. Use the arrow keys on an edge to move between edges.
      </figcaption>
      <svg
        class="ring-svg"
        viewBox={`0 0 ${box().width} ${box().height}`}
        preserveAspectRatio="xMidYMid meet"
        role="group"
        aria-label="Witness cycle"
      >
        <defs>
          <For each={LEGEND}>
            {(l) => (
              <marker
                id={`arrow-${l.family}`}
                viewBox="0 0 10 10"
                refX="8"
                refY="5"
                markerWidth="14"
                markerHeight="14"
                markerUnits="userSpaceOnUse"
                orient="auto-start-reverse"
              >
                <path d="M 0 0 L 10 5 L 0 10 z" class={`arrow arrow-${l.family}`} />
              </marker>
            )}
          </For>
        </defs>
        <For each={layout().nodes}>
          {(node) => {
            const txn = (): TxnRef | undefined => props.txns[node.index];
            const lines = (): string[] => {
              const t = txn();
              if (t === undefined) return [];
              const done = t.complete === null ? undefined : props.ops.get(t.complete);
              return txnMops(props.ops.get(t.invoke), done).map(mopText);
            };
            const involved = (): boolean => {
              const e = props.edges[props.selected];
              const t = txn();
              return e !== undefined && t !== undefined && (e.from === t.txn || e.to === t.txn);
            };
            return (
              <g
                class="ring-node"
                classList={{ "is-involved": involved() }}
                transform={`translate(${node.x - node.w / 2} ${node.y - node.h / 2})`}
              >
                <title>{[txnName(txn()?.txn ?? 0), ...lines()].join("\n")}</title>
                <rect class="ring-card" width={node.w} height={node.h} rx="8" />
                <text class="ring-card-title" x="12" y="22">
                  {txnName(txn()?.txn ?? 0)}
                  <tspan class="ring-card-meta" dx="8">
                    p{txn()?.process} s{txn()?.session}
                  </tspan>
                </text>
                <For each={lines().slice(0, node.h >= 84 ? 3 : 2)}>
                  {(line, i) => (
                    <text class="ring-card-op" x="12" y={42 + i() * 16}>
                      {clip(line, Math.floor((node.w - 20) / 7))}
                    </text>
                  )}
                </For>
              </g>
            );
          }}
        </For>
        <For each={layout().edges}>
          {(geo) => {
            const edge = (): WitnessEdge | undefined => props.edges[geo.index];
            const style = () => {
              const e = edge();
              return e === undefined ? null : edgeStyle(e);
            };
            const selected = (): boolean => props.selected === geo.index;
            const labelW = (): number => (style()?.label.length ?? 0) * 7.2 + 14;
            return (
              <Show when={style()}>
                {(s) => (
                  <g
                    ref={(el) => (edgeRefs[geo.index] = el)}
                    class={`ring-edge edge-${s().family}`}
                    classList={{ "is-selected": selected(), "is-predicate": edge()?.source === "predicate" }}
                    role="button"
                    tabindex={selected() ? 0 : -1}
                    aria-pressed={selected()}
                    aria-label={edge() === undefined ? "" : edgeAria(edge() as WitnessEdge)}
                    data-edge={geo.index}
                    onClick={() => {
                      props.onSelect(geo.index);
                    }}
                    onKeyDown={(e) => {
                      onKey(e, geo.index);
                    }}
                  >
                    <path class="edge-hit" d={geo.path} />
                    <path
                      class="edge-line"
                      d={geo.path}
                      stroke-dasharray={s().dash === "" ? undefined : s().dash}
                      marker-end={`url(#arrow-${s().family})`}
                    />
                    <rect
                      class="edge-label-bg"
                      x={geo.labelX - labelW() / 2}
                      y={geo.labelY - 11}
                      width={labelW()}
                      height="22"
                      rx="11"
                    />
                    <text class="edge-label" x={geo.labelX} y={geo.labelY + 4} text-anchor="middle">
                      {s().label}
                    </text>
                  </g>
                )}
              </Show>
            );
          }}
        </For>
      </svg>
    </figure>
  );
}

function LegendLine(props: { family: EdgeFamily }): JSX.Element {
  const line = lineFor(props.family);
  return (
    <svg class="legend-line" width="36" height="10" aria-hidden="true">
      <line
        x1="2"
        y1="5"
        x2="34"
        y2="5"
        class={`legend-stroke edge-${props.family}`}
        stroke-dasharray={line.dash === "" ? undefined : line.dash}
      />
    </svg>
  );
}

/** Legend: colour, line style and label for each edge family. */
export function EdgeLegend(): JSX.Element {
  return (
    <ul class="legend" aria-label="Edge legend">
      <For each={LEGEND}>
        {(l) => (
          <li class="legend-item" title={FAMILY_TEXT[l.family]}>
            <LegendLine family={l.family} />
            <span>{l.label}</span>
            <span class="sr-only">
              , {lineFor(l.family).lineName}: {FAMILY_TEXT[l.family]}
            </span>
          </li>
        )}
      </For>
    </ul>
  );
}
