import { fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";
import MatrixView from "./Matrix";
import EvidenceView from "./Evidence";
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
    expect(screen.getByText("no time recorded (not run or did not finish)")).toBeTruthy();
    expect(screen.getByText("2,000 ops/s")).toBeTruthy();
    expect(screen.getAllByText("not run").length).toBeGreaterThan(0);
    expect(screen.getByText(/max transactions 3/)).toBeTruthy();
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
