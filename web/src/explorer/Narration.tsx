/** Narration panel: one step per edge, selectable, in cycle order. */
import { createMemo, For, type JSX, Show } from "solid-js";
import type { WitnessEdge } from "../gen/types";
import { edgeStyle } from "./edges";
import { narrateEdges } from "./narrate";
import { nextIndex } from "./Ring";

export interface NarrationProps {
  edges: readonly WitnessEdge[];
  tables: readonly string[];
  selected: number;
  onSelect: (index: number) => void;
  /** Called for "open in predicate ribbon" on predicate steps. */
  onOpenRibbon?: (index: number) => void;
}

export function Narration(props: NarrationProps): JSX.Element {
  const steps = createMemo(() => narrateEdges(props.edges, { tables: props.tables }));
  const refs: HTMLButtonElement[] = [];
  return (
    <section class="narration" aria-labelledby="narration-title">
      <header class="panel-head">
        <h2 id="narration-title" class="panel-title">
          Why this is a cycle
        </h2>
        <span class="muted small">{steps().length} steps</span>
      </header>
      <ol class="steps">
        <For each={steps()}>
          {(step) => {
            const edge = (): WitnessEdge | undefined => props.edges[step.index];
            const selected = (): boolean => props.selected === step.index;
            return (
              <li class="step" classList={{ "is-selected": selected() }}>
                <button
                  ref={(el) => (refs[step.index] = el)}
                  type="button"
                  class="step-button"
                  aria-pressed={selected()}
                  tabIndex={selected() ? 0 : -1}
                  data-step={step.index}
                  onClick={() => {
                    props.onSelect(step.index);
                  }}
                  onKeyDown={(e) => {
                    const next = nextIndex(e.key, step.index, steps().length);
                    if (next === null) return;
                    e.preventDefault();
                    props.onSelect(next);
                    refs[next]?.focus();
                  }}
                >
                  <span class="step-head">
                    <span class="step-num">{step.index + 1}</span>
                    <span class="step-title">{step.title}</span>
                    <Show when={edge()}>
                      {(e) => (
                        <span class={`step-kind edge-${edgeStyle(e()).family}`} aria-hidden="true">
                          {edgeStyle(e()).label}
                        </span>
                      )}
                    </Show>
                  </span>
                  <span class="step-basis">{step.basis}</span>
                  <For each={step.sentences}>{(s) => <span class="step-text">{s}</span>}</For>
                </button>
                <Show when={selected() && edge()?.source === "predicate" && props.onOpenRibbon}>
                  {(open) => (
                    <a
                      class="step-link"
                      href="#/ribbon"
                      onClick={(e) => {
                        e.preventDefault();
                        open()(step.index);
                      }}
                    >
                      Open in predicate ribbon
                    </a>
                  )}
                </Show>
              </li>
            );
          }}
        </For>
      </ol>
    </section>
  );
}
