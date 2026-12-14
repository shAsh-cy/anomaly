/**
 * Light and dark themes. The default follows `prefers-color-scheme`; the
 * toggle stores an explicit choice and sets `data-theme` on <html>.
 */
import { createSignal } from "solid-js";

export type Theme = "light" | "dark";

const KEY = "anomaly-theme";

function systemTheme(): Theme {
  return typeof matchMedia === "function" && matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function storedTheme(): Theme | null {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "dark" ? v : null;
  } catch {
    return null;
  }
}

const [theme, setThemeSignal] = createSignal<Theme>(storedTheme() ?? systemTheme());

export { theme };

/** Apply the current theme to the document. */
export function applyTheme(t: Theme = theme()): void {
  document.documentElement.dataset.theme = t;
}

export function setTheme(t: Theme): void {
  setThemeSignal(t);
  try {
    localStorage.setItem(KEY, t);
  } catch {
    // Storage may be unavailable (private mode); the choice lasts for the visit.
  }
  applyTheme(t);
}

export function toggleTheme(): void {
  setTheme(theme() === "dark" ? "light" : "dark");
}
