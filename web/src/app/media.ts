/** Media-query signals shared by components. */
import { createSignal, type Accessor } from "solid-js";

export const NARROW_QUERY = "(max-width: 880px)";

/** A signal that follows a media query; false where matchMedia is missing. */
export function mediaSignal(query: string): Accessor<boolean> {
  if (typeof matchMedia !== "function") return () => false;
  const mql = matchMedia(query);
  const [matches, setMatches] = createSignal(mql.matches);
  mql.addEventListener("change", (e) => setMatches(e.matches));
  return matches;
}

let narrow: Accessor<boolean> | undefined;

/** True on phone-sized screens, where the hero stacks. */
export function isNarrow(): boolean {
  narrow ??= mediaSignal(NARROW_QUERY);
  return narrow();
}
