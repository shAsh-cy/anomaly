import { type JSX, Show } from "solid-js";

export type ChipTone = "neutral" | "good" | "bad" | "warn" | "accent";

export interface ChipProps {
  tone?: ChipTone;
  children: JSX.Element;
  /** When set the chip is a toggle button. */
  pressed?: boolean;
  onClick?: () => void;
  title?: string;
}

/** A small label. Tone is always paired with text, never colour alone. */
export function Chip(props: ChipProps): JSX.Element {
  const cls = (): string => `chip chip-${props.tone ?? "neutral"}`;
  return (
    <Show
      when={props.onClick}
      fallback={
        <span class={cls()} title={props.title}>
          {props.children}
        </span>
      }
    >
      {(onClick) => (
        <button
          type="button"
          class={`${cls()} chip-button`}
          aria-pressed={props.pressed === true}
          title={props.title}
          onClick={() => {
            onClick()();
          }}
        >
          {props.children}
        </button>
      )}
    </Show>
  );
}
