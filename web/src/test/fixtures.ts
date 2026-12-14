/** Typed access to the JSON fixtures for unit tests. */
import { validate } from "../data/guard";
import { type Scenario, scenarioCheck } from "../data/schemas";
import miss from "../fixtures/data/scenarios/fx-predicate-miss.json";
import skew from "../fixtures/data/scenarios/fx-write-skew.json";
import realtime from "../fixtures/data/scenarios/fx-realtime.json";
import clean from "../fixtures/data/scenarios/fx-clean.json";
import index from "../fixtures/data/scenarios/index.json";
import matrix from "../fixtures/data/matrix.json";
import planted from "../fixtures/data/planted.json";
import bench from "../fixtures/data/bench.json";
import enumeration from "../fixtures/data/enumeration.json";
import elle from "../fixtures/data/elle.json";

function scenario(raw: unknown): Scenario {
  const r = validate(scenarioCheck, raw);
  if (!r.ok) throw new Error(r.error);
  return r.value;
}

export const SCENARIOS = {
  miss: scenario(miss),
  skew: scenario(skew),
  realtime: scenario(realtime),
  clean: scenario(clean),
};

export const RAW: Record<string, unknown> = {
  "scenarios/index.json": index,
  "scenarios/fx-predicate-miss.json": miss,
  "scenarios/fx-write-skew.json": skew,
  "scenarios/fx-realtime.json": realtime,
  "scenarios/fx-clean.json": clean,
  "matrix.json": matrix,
  "planted.json": planted,
  "bench.json": bench,
  "enumeration.json": enumeration,
  "elle.json": elle,
};

/** A fetch that serves the fixtures under /data/, 404 otherwise. */
export function fixtureFetch(overrides: Record<string, unknown> = {}): (url: string) => Promise<Response> {
  return (url: string) => {
    const path = url.replace(/^.*\/data\//, "");
    const body = path in overrides ? overrides[path] : RAW[path];
    if (body === undefined) return Promise.resolve(new Response("", { status: 404 }));
    return Promise.resolve(
      new Response(typeof body === "string" ? body : JSON.stringify(body), {
        status: 200,
        headers: { "content-type": "application/json" },
      }),
    );
  };
}

export function anomalyOf(s: Scenario) {
  const a = s.report.anomalies[0];
  if (a === undefined) throw new Error("fixture has no anomaly");
  return a;
}
