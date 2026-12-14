import { type JSX, Show, splitProps } from "solid-js";

export interface CardProps extends JSX.HTMLAttributes<HTMLElement> {
  heading?: string;
  /** Heading level for the card title. */
  level?: 2 | 3;
  actions?: JSX.Element;
}

/** A surface with an optional heading row. Rendered as a section. */
export function Card(props: CardProps): JSX.Element {
  const [local, rest] = splitProps(props, ["heading", "level", "actions", "class", "children"]);
  return (
    <section class={`card ${local.class ?? ""}`} {...rest}>
      <Show when={local.heading !== undefined || local.actions !== undefined}>
        <header class="card-head">
          <Show when={local.heading}>
            {(h) => (local.level === 3 ? <h3 class="card-title">{h()}</h3> : <h2 class="card-title">{h()}</h2>)}
          </Show>
          <Show when={local.actions}>
            <div class="card-actions">{local.actions}</div>
          </Show>
        </header>
      </Show>
      {local.children}
    </section>
  );
}
