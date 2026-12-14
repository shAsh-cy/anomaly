import { createSignal, For, type JSX } from "solid-js";

export interface ToastItem {
  id: number;
  text: string;
  tone: "neutral" | "bad";
}

const [toasts, setToasts] = createSignal<ToastItem[]>([]);
let nextId = 1;

/** Show a short message in the polite live region; it clears itself. */
export function toast(text: string, tone: ToastItem["tone"] = "neutral", ms = 4000): number {
  const id = nextId++;
  setToasts((list) => [...list, { id, text, tone }]);
  setTimeout(() => {
    dismiss(id);
  }, ms);
  return id;
}

export function dismiss(id: number): void {
  setToasts((list) => list.filter((t) => t.id !== id));
}

export function currentToasts(): ToastItem[] {
  return toasts();
}

/** Mount once near the root. */
export function ToastRegion(): JSX.Element {
  return (
    <div class="toast-region" role="status" aria-live="polite">
      <For each={toasts()}>
        {(t) => (
          <div class={`toast toast-${t.tone}`}>
            <span>{t.text}</span>
            <button
              type="button"
              class="toast-close"
              aria-label="Dismiss message"
              onClick={() => {
                dismiss(t.id);
              }}
            >
              x
            </button>
          </div>
        )}
      </For>
    </div>
  );
}
