/** Typed messages between the page and the checker worker. */
import type { Op, Report } from "../gen/types";
import { type Check, int, literal, obj, str, validate } from "../data/guard";
import type { StartupTiming } from "./wasm";

export type { StartupTiming } from "./wasm";

/** Default size cap for uploaded histories: 50 MB, as in the CLI's limits. */
export const DEFAULT_MAX_BYTES = 50 * 1024 * 1024;

export interface CheckRequestOptions {
  /** Inputs larger than this are refused before reading. */
  maxBytes: number;
  /** Cycle-search budget in steps; null is unlimited. */
  stepBudget: number | null;
}

export type Stage = "reading" | "checking";

export type CheckRequest = {
  type: "check";
  id: number;
  /** A file to read in chunks, or text already in memory. */
  source: Blob | string;
  options: CheckRequestOptions;
};

/**
 * The first message to a new worker: start the checker, compiling the
 * module unless one compiled by an earlier worker is given.
 */
export type StartRequest = { type: "start"; module: WebAssembly.Module | null };

export type ToWorker = StartRequest | CheckRequest;

export type CheckErrorKind = "malformed" | "too-large" | "limit" | "unsupported" | "unavailable" | "internal";

export interface CheckError {
  kind: CheckErrorKind;
  /** 1-based line, 0 when not tied to a line. */
  line: number;
  message: string;
}

/** Time of one `check` call in the worker, in milliseconds. */
export interface CheckTiming {
  checkMs: number;
  /** 1 for the first check of this module instance, then 2, 3 and so on. */
  checkNumber: number;
}

export interface CheckResult {
  report: Report;
  timing: CheckTiming;
  /** Table names from the history header. */
  tables: string[];
  /** The operations the report refers to. */
  ops: Op[];
}

export type FromWorker =
  | { type: "ready"; startup: StartupTiming; module: WebAssembly.Module }
  | { type: "wasm-unavailable"; message: string }
  | { type: "progress"; id: number; stage: Stage; loaded: number; total: number }
  | { type: "result"; id: number; result: CheckResult }
  | { type: "error"; id: number; error: CheckError };

const errorBody: Check<CheckError> = obj({
  kind: literal("malformed", "too-large", "limit", "unsupported", "unavailable", "internal"),
  line: int,
  message: str,
});

/** Parse the `{"error":{...}}` object the WASM module returns, if it is one. */
export function wasmError(value: unknown): CheckError | null {
  if (typeof value !== "object" || value === null || !("error" in value)) return null;
  const parsed = validate(errorBody, value.error);
  return parsed.ok
    ? parsed.value
    : { kind: "internal", line: 0, message: "the checker returned an unreadable error" };
}
