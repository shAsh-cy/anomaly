import { fireEvent, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import { listenToHash, navigate, parseHash, view } from "./route";
import { applyTheme, setTheme, theme, toggleTheme } from "./theme";
import { isNarrow, mediaSignal } from "./media";
import { fixtureFetch } from "../test/fixtures";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("routing", () => {
  it("parses hashes and defaults to the explorer", () => {
    expect(parseHash("")).toBe("explorer");
    expect(parseHash("#/matrix")).toBe("matrix");
    expect(parseHash("#check?x=1")).toBe("check");
    expect(parseHash("#/nope")).toBe("explorer");
  });

  it("navigates and follows hash changes", () => {
    const stop = listenToHash();
    navigate("evidence");
    expect(view()).toBe("evidence");
    expect(location.hash).toBe("#/evidence");
    location.hash = "#/matrix";
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    expect(view()).toBe("matrix");
    stop();
    navigate("explorer");
  }, 60_000);
});

describe("theme", () => {
  it("toggles, stores and applies the theme", () => {
    setTheme("light");
    expect(document.documentElement.dataset.theme).toBe("light");
    toggleTheme();
    expect(theme()).toBe("dark");
    applyTheme();
    expect(document.documentElement.dataset.theme).toBe("dark");
    setTheme("light");
  });
});

describe("media", () => {
  it("follows a media query and is false without matchMedia", () => {
    vi.stubGlobal("matchMedia", undefined);
    expect(mediaSignal("(min-width: 1px)")()).toBe(false);
    let listener: ((e: { matches: boolean }) => void) | undefined;
    vi.stubGlobal("matchMedia", () => ({
      matches: true,
      addEventListener: (_: string, f: (e: { matches: boolean }) => void) => {
        listener = f;
      },
    }));
    const m = mediaSignal("(max-width: 1px)");
    expect(m()).toBe(true);
    listener?.({ matches: false });
    expect(m()).toBe(false);
    expect(typeof isNarrow()).toBe("boolean");
  });
});

describe("App", () => {
  // Views are loaded lazily; under a loaded host the import can take
  // longer than findBy's default 1 s.
  const LAZY = { timeout: 10_000 };

  it("renders the shell and switches views", async () => {
    vi.stubGlobal("fetch", fixtureFetch());
    render(() => <App />);
    expect(screen.getByText("an anomaly microscope")).toBeTruthy();
    await screen.findByText(/so T2 read absent/, undefined, LAZY);
    fireEvent.click(screen.getByRole("tab", { name: "Matrix" }));
    await screen.findByText("refdb SI (fixture)", undefined, LAZY);
    fireEvent.click(screen.getByRole("tab", { name: "Evidence" }));
    await screen.findByText("Soundness enumeration", undefined, LAZY);
    fireEvent.click(screen.getByRole("tab", { name: "Predicate ribbon" }));
    await screen.findByText(/Predicate ribbon: T2 rw T3/, undefined, LAZY);
    fireEvent.click(screen.getByText("Back to explorer"));
    await screen.findByText(/so T2 read absent/, undefined, LAZY);
    fireEvent.click(screen.getByText("Open in predicate ribbon"));
    await screen.findByText(/Predicate ribbon: T2 rw T3/, undefined, LAZY);
    const before = theme();
    fireEvent.click(screen.getByText(before === "dark" ? "Light theme" : "Dark theme"));
    expect(theme()).not.toBe(before);
    navigate("explorer");
  }, 60_000);
});
