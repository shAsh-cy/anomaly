import { For, type JSX } from "solid-js";

export interface TabItem<K extends string> {
  id: K;
  label: string;
}

export interface TabsProps<K extends string> {
  items: readonly TabItem<K>[];
  selected: K;
  onSelect: (id: K) => void;
  label: string;
  /** Id prefix linking tabs to their panel. */
  idPrefix: string;
}

/**
 * A tab list with roving focus: arrow keys move between tabs, Home and End
 * jump to the ends; activation follows focus.
 */
export function Tabs<K extends string>(props: TabsProps<K>): JSX.Element {
  const refs: HTMLButtonElement[] = [];
  const move = (from: number, delta: number | "home" | "end"): void => {
    const n = props.items.length;
    const to = delta === "home" ? 0 : delta === "end" ? n - 1 : (from + delta + n) % n;
    const item = props.items[to];
    if (item === undefined) return;
    props.onSelect(item.id);
    refs[to]?.focus();
  };
  const onKey = (i: number, e: KeyboardEvent): void => {
    const map: Record<string, number | "home" | "end"> = {
      ArrowRight: 1,
      ArrowLeft: -1,
      Home: "home",
      End: "end",
    };
    const delta = map[e.key];
    if (delta === undefined) return;
    e.preventDefault();
    move(i, delta);
  };
  return (
    <div class="tabs" role="tablist" aria-label={props.label}>
      <For each={props.items}>
        {(item, i) => (
          <button
            ref={(el) => (refs[i()] = el)}
            type="button"
            role="tab"
            id={`${props.idPrefix}-tab-${item.id}`}
            aria-selected={props.selected === item.id}
            aria-controls={`${props.idPrefix}-panel`}
            tabIndex={props.selected === item.id ? 0 : -1}
            class="tab"
            onClick={() => {
              props.onSelect(item.id);
            }}
            onKeyDown={(e) => {
              onKey(i(), e);
            }}
          >
            {item.label}
          </button>
        )}
      </For>
    </div>
  );
}
