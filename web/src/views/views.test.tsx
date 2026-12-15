import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import MatrixView from "./Matrix";
import EvidenceView, { boundGroups, ElleBody, notRunReason, secs } from "./Evidence";
import { Provenance, splitCommands } from "./Provenance";
import { fixtureFetch } from "../test/fixtures";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("Matrix view", () => {
  it("renders cells, switches fault profile and forces not run for hosted targets", async () => {
    vi.stubGlobal("fetch", fixtureFetch());
    const { container } = render(() => <MatrixView />);
    await screen.findByText("refdb SI (fixture)");
    const hostedCells = [...container.querySelectorAll("tbody tr")].map((r) => r.children[3]?.textContent);
    expect(hostedCells).toEqual(["not run", "not run", "not run"]);
    expect(screen.getByText("not detected")).toBeTruthy();
    fireEvent.click(screen.getByText("partition"));
    expect(screen.getByText("n/a")).toBeTruthy();
    expect(screen.getByText(/fixture: hand-written test data/)).toBeTruthy();
  });

  it("shows not run without data and an error for invalid data", async () => {
    vi.stubGlobal("fetch", fixtureFetch({ "matrix.json": undefined }));
    vi.stubGlobal("fetch", () => Promise.resolve(new Response("", { status: 404 })));
    const a = render(() => <MatrixView />);
    await a.findByText("Matrix: not run");
    a.unmount();
    vi.stubGlobal("fetch", fixtureFetch({ "matrix.json": { v: 1 } }));
    render(() => <MatrixView />);
    await screen.findByText("The matrix file is not valid");
  });
});

describe("Evidence view", () => {
  it("renders every card from generated files with provenance", async () => {
    vi.stubGlobal("fetch", fixtureFetch());
    const { container } = render(() => <EvidenceView />);
    await screen.findByText("fixture machine", { exact: false });
    await waitFor(() => {
      expect(container.querySelectorAll(".provenance")).toHaveLength(5);
    });
    expect(screen.getByText("90.0%")).toBeTruthy();
    expect(screen.getByText("not computed")).toBeTruthy();
    expect(screen.getByText("no time recorded")).toBeTruthy();
    expect(screen.getByText("2,000/s")).toBeTruthy();
    expect(screen.getAllByText("not run").length).toBeGreaterThan(0);
    expect(screen.getByText(/max transactions/)).toBeTruthy();
  });

  it("says not run for each missing file and flags invalid ones", async () => {
    vi.stubGlobal("fetch", fixtureFetch({ "elle.json": { v: 1 }, "bench.json": undefined, "planted.json": undefined }));
    vi.stubGlobal("fetch", (url: string) =>
      /bench|planted|enumeration/.test(url) ? Promise.resolve(new Response("", { status: 404 })) : fixtureFetch({ "elle.json": { v: 1 } })(url),
    );
    render(() => <EvidenceView />);
    await waitFor(() => {
      expect(screen.getAllByText("Not run")).toHaveLength(4);
    });
    expect(await screen.findByText("File not valid")).toBeTruthy();
  });
});

describe("Evidence helpers", () => {
  it("groups bounds by their preset prefix in file order", () => {
    expect(
      boundGroups([
        { name: "tiny: rows", value: 1 },
        { name: "tiny: attr values", value: 2 },
        { name: "small: rows", value: 2 },
        { name: "plain", value: 3 },
      ]),
    ).toEqual([
      { group: "tiny", items: [{ name: "rows", value: 1 }, { name: "attr values", value: 2 }] },
      { group: "small", items: [{ name: "rows", value: 2 }] },
      { group: "", items: [{ name: "plain", value: 3 }] },
    ]);
  });

  it("formats seconds", () => {
    expect(secs(0.048389)).toBe("0.0484 s");
    expect(secs(40.98)).toBe("41.0 s");
    expect(secs(123.4)).toBe("123 s");
  });

  it("says not run, with the file's reason, when the Elle file has no rows", () => {
    const by = "node scripts/gen/all.ts (Elle not run: elle-cli not installed; see docs/ORACLES.md)";
    const a = render(() => <ElleBody e={{ v: 1, generated_by: by, generated_at: "t", rows: [] }} />);
    expect(screen.getByText("Not run")).toBeTruthy();
    expect(screen.getByText(/Elle not run: elle-cli not installed; see docs\/ORACLES\.md\./)).toBeTruthy();
    expect(a.container.querySelector("table")).toBeNull();
    a.unmount();
    render(() => <ElleBody e={{ v: 1, generated_by: "x", generated_at: "t", rows: [] }} />);
    expect(screen.getByText(/The file gives no reason/)).toBeTruthy();
  });

  it("reads the not-run note from a command", () => {
    expect(notRunReason("x (elle not run: no binary)")).toBe("Elle not run: no binary.");
    expect(notRunReason("x (other note)")).toBeNull();
    expect(notRunReason("x")).toBeNull();
  });
});

describe("Provenance", () => {
  it("splits command lists outside parentheses", () => {
    expect(splitCommands("a --x; b (c; d); e")).toEqual(["a --x", "b (c; d)", "e"]);
    expect(splitCommands("one")).toEqual(["one"]);
  });

  it("lists one command per line", () => {
    const { container } = render(() => <Provenance meta={{ v: 1, generated_by: "a; b", generated_at: "t" }} />);
    expect(container.querySelectorAll(".provenance-commands li")).toHaveLength(2);
    expect(screen.getByText(/these commands/)).toBeTruthy();
  });
});
