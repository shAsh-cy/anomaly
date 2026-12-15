/**
 * Shapes of the generated data files the app reads from `data/` (see
 * `web/DATA.md`). Every file is optional; a missing or invalid file shows
 * an empty state. Each shape has a runtime check; no number shown in the UI
 * comes from anywhere else.
 */
import type { Report } from "../gen/types";
import {
  arr,
  bool,
  type Check,
  dict,
  literal,
  nonNegInt,
  nullable,
  num,
  obj,
  str,
  ValidationError,
} from "./guard";
import { reportCheck } from "./report";

/** Fields every data file carries. */
export interface Meta {
  /** Format version, currently 1. */
  v: 1;
  /** The committed command that produced the file. */
  generated_by: string;
  /** ISO 8601 timestamp of the run. */
  generated_at: string;
}

const meta = { v: literal(1), generated_by: str, generated_at: str };

const SLUG = /^[a-z0-9][a-z0-9-]{0,63}$/;
const slug: Check<string> = (v, path) => {
  const s = str(v, path);
  if (!SLUG.test(s)) throw new ValidationError(path, "expected a lowercase slug");
  return s;
};
const fileName: Check<string> = (v, path) => {
  const s = str(v, path);
  if (!/^[a-z0-9][a-z0-9-]{0,63}\.json$/.test(s)) {
    throw new ValidationError(path, "expected a file name like name.json");
  }
  return s;
};
const rate: Check<number> = (v, path) => {
  const n = num(v, path);
  if (n < 0 || n > 1) throw new ValidationError(path, "expected a rate between 0 and 1");
  return n;
};

// scenarios/index.json

export interface ScenarioMeta {
  id: string;
  title: string;
  summary: string;
  /** File name inside `data/scenarios/`. */
  file: string;
}
export interface ScenarioIndex extends Meta {
  scenarios: ScenarioMeta[];
}
export const scenarioIndexCheck: Check<ScenarioIndex> = obj({
  ...meta,
  scenarios: arr(obj({ id: slug, title: str, summary: str, file: fileName })),
});

// scenarios/<id>.json

export interface Scenario extends Meta {
  id: string;
  title: string;
  description: string;
  /** The history as JSONL text (header line, then operations). */
  history: string;
  /** The checker's report for `history`. */
  report: Report;
  /** Id of the anomaly to feature; null means the first one. */
  anomaly: number | null;
}
export const scenarioCheck: Check<Scenario> = obj({
  ...meta,
  id: slug,
  title: str,
  description: str,
  history: str,
  report: reportCheck,
  anomaly: nullable(nonNegInt),
});

// planted.json

export type PlantedResult = "detected" | "missed" | "not-run";
export interface PlantedBug {
  id: string;
  description: string;
  /** Result per checker name listed in `checkers`. */
  results: Record<string, PlantedResult>;
}
export interface Planted extends Meta {
  checkers: string[];
  bugs: PlantedBug[];
}
export const plantedCheck: Check<Planted> = obj({
  ...meta,
  checkers: arr(str),
  bugs: arr(
    obj({
      id: str,
      description: str,
      results: dict(literal("detected", "missed", "not-run")),
    }),
  ),
});

// bench.json

export interface BenchRow {
  checker: string;
  workload: string;
  /** Operations in the benchmarked history. */
  ops: number;
  /** Wall time, or null when the checker was not run or did not finish. */
  seconds: number | null;
  ops_per_sec: number | null;
}
export interface Bench extends Meta {
  /** Free-text machine description. */
  machine: string;
  rows: BenchRow[];
}
export const benchCheck: Check<Bench> = obj({
  ...meta,
  machine: str,
  rows: arr(
    obj({
      checker: str,
      workload: str,
      ops: nonNegInt,
      seconds: nullable(num),
      ops_per_sec: nullable(num),
    }),
  ),
});

// enumeration.json

export interface EnumerationFamily {
  family: string;
  /** Histories enumerated. */
  histories: number;
  /** Histories the oracle found inconsistent (for at least one model). */
  oracle_inconsistent: number;
  /** Of those, how many the checker reported. */
  reported: number;
  /** Checker reports the oracle refuted; must be 0. */
  false_positives: number;
  /** reported / oracle_inconsistent as computed by the generator, or null. */
  completeness: number | null;
}
export interface Enumeration extends Meta {
  /** Enumeration bounds, for example max transactions or rows. */
  bounds: { name: string; value: number }[];
  families: EnumerationFamily[];
}
export const enumerationCheck: Check<Enumeration> = obj({
  ...meta,
  bounds: arr(obj({ name: str, value: num })),
  families: arr(
    obj({
      family: str,
      histories: nonNegInt,
      oracle_inconsistent: nonNegInt,
      reported: nonNegInt,
      false_positives: nonNegInt,
      completeness: nullable(rate),
    }),
  ),
});

// elle.json

export interface ElleRow {
  family: string;
  histories: number;
  /** Both checkers gave the same verdict. */
  agree: number;
  /** Only Anomaly reported an anomaly. */
  anomaly_only: number;
  /** Only Elle reported an anomaly. */
  elle_only: number;
}
export interface Elle extends Meta {
  rows: ElleRow[];
}
export const elleCheck: Check<Elle> = obj({
  ...meta,
  rows: arr(
    obj({
      family: str,
      histories: nonNegInt,
      agree: nonNegInt,
      anomaly_only: nonNegInt,
      elle_only: nonNegInt,
    }),
  ),
});

// matrix.json

export type MatrixStatus = "detected" | "not-detected" | "not-run" | "not-applicable";
export interface MatrixTarget {
  id: string;
  label: string;
  /** Hosted targets always render as "not run" in the UI (rule R7). */
  hosted: boolean;
}
export interface MatrixCell {
  target: string;
  class: string;
  fault: string;
  status: MatrixStatus;
  runs: number | null;
}
export interface Matrix extends Meta {
  targets: MatrixTarget[];
  classes: string[];
  faults: { id: string; label: string }[];
  cells: MatrixCell[];
}
export const matrixCheck: Check<Matrix> = obj({
  ...meta,
  targets: arr(obj({ id: str, label: str, hosted: bool })),
  classes: arr(str),
  faults: arr(obj({ id: str, label: str })),
  cells: arr(
    obj({
      target: str,
      class: str,
      fault: str,
      status: literal("detected", "not-detected", "not-run", "not-applicable"),
      runs: nullable(nonNegInt),
    }),
  ),
});
