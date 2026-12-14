import { type JSX, Show } from "solid-js";

export interface EmptyStateProps {
  title: string;
  children?: JSX.Element;
  tone?: "neutral" | "bad" | "warn";
  /** Optional action, for example a retry button. */
  action?: JSX.Element;
  /** Role for screen readers; "alert" for errors. */
  role?: "status" | "alert";
}

/** A designed empty, missing-data or error state. */
export function EmptyState(props: EmptyStateProps): JSX.Element {
  return (
    <div class={`empty empty-${props.tone ?? "neutral"}`} role={props.role ?? "status"}>
      <p class="empty-title">{props.title}</p>
      <Show when={props.children}>
        <div class="empty-body">{props.children}</div>
      </Show>
      <Show when={props.action}>
        <div class="empty-action">{props.action}</div>
      </Show>
    </div>
  );
}
