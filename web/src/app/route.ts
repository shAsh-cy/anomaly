/** Hash routing between the five views; no router library. */
import { createSignal } from "solid-js";

export type ViewId = "explorer" | "ribbon" | "matrix" | "evidence" | "check";

export const VIEWS: readonly { id: ViewId; label: string }[] = [
  { id: "explorer", label: "Explorer" },
  { id: "ribbon", label: "Predicate ribbon" },
  { id: "matrix", label: "Matrix" },
  { id: "evidence", label: "Evidence" },
  { id: "check", label: "Check your own" },
];

export function parseHash(hash: string): ViewId {
  const id = hash.replace(/^#\/?/, "").split(/[?/]/)[0] ?? "";
  return VIEWS.find((v) => v.id === id)?.id ?? "explorer";
}

const [view, setViewSignal] = createSignal<ViewId>(parseHash(typeof location === "undefined" ? "" : location.hash));

export { view };

export function navigate(id: ViewId): void {
  setViewSignal(id);
  const next = `#/${id}`;
  if (location.hash !== next) history.pushState(null, "", next);
}

/** Keep the signal in step with back/forward and typed URLs. */
export function listenToHash(): () => void {
  const onHash = (): void => {
    setViewSignal(parseHash(location.hash));
  };
  window.addEventListener("hashchange", onHash);
  return () => {
    window.removeEventListener("hashchange", onHash);
  };
}
