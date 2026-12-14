/**
 * State machine of the "check your own history" view. Pure: the view feeds
 * events from the file picker and the worker client and renders the state.
 */
import type { CheckError, CheckResult, Stage } from "../worker/protocol";

export type CheckState =
  | { kind: "empty" }
  | { kind: "loading"; name: string; size: number }
  | { kind: "progress"; name: string; stage: Stage; loaded: number; total: number }
  | { kind: "too-large"; name: string; size: number; cap: number | null }
  | { kind: "malformed"; name: string; line: number; message: string }
  | { kind: "limit"; name: string; line: number; message: string }
  | { kind: "unsupported"; name: string; message: string }
  | { kind: "no-anomalies"; name: string; result: CheckResult }
  | { kind: "anomalies"; name: string; result: CheckResult }
  | { kind: "budget-exhausted"; name: string; result: CheckResult }
  | { kind: "wasm-unavailable"; message: string };

export type CheckEvent =
  | { type: "select"; name: string; size: number; cap: number }
  | { type: "progress"; stage: Stage; loaded: number; total: number }
  | { type: "result"; result: CheckResult }
  | { type: "error"; error: CheckError }
  | { type: "cancel" }
  | { type: "wasm-unavailable"; message: string }
  | { type: "reset" };

export const BUSY: ReadonlySet<CheckState["kind"]> = new Set(["loading", "progress"]);

function sizeOf(state: CheckState): number {
  if ("size" in state) return state.size;
  return "total" in state ? state.total : 0;
}

function nameOf(state: CheckState): string {
  return "name" in state ? state.name : "";
}

export function reduce(state: CheckState, event: CheckEvent): CheckState {
  if (state.kind === "wasm-unavailable" && event.type !== "reset") return state;
  switch (event.type) {
    case "reset":
    case "cancel":
      return { kind: "empty" };
    case "wasm-unavailable":
      return { kind: "wasm-unavailable", message: event.message };
    case "select":
      return event.size > event.cap
        ? { kind: "too-large", name: event.name, size: event.size, cap: event.cap }
        : { kind: "loading", name: event.name, size: event.size };
    case "progress":
      if (!BUSY.has(state.kind)) return state;
      return { kind: "progress", name: nameOf(state), stage: event.stage, loaded: event.loaded, total: event.total };
    case "result": {
      if (!BUSY.has(state.kind)) return state;
      const name = nameOf(state);
      const { report } = event.result;
      if (report.budget_exhausted) return { kind: "budget-exhausted", name, result: event.result };
      return report.anomalies.length > 0
        ? { kind: "anomalies", name, result: event.result }
        : { kind: "no-anomalies", name, result: event.result };
    }
    case "error":
      return errorState(state, event.error);
  }
}

function errorState(state: CheckState, error: CheckError): CheckState {
  if (!BUSY.has(state.kind)) return state;
  const name = nameOf(state);
  switch (error.kind) {
    case "too-large":
      return { kind: "too-large", name, size: sizeOf(state), cap: null };
    case "limit":
      return { kind: "limit", name, line: error.line, message: error.message };
    case "unsupported":
      return { kind: "unsupported", name, message: error.message };
    case "unavailable":
      return { kind: "wasm-unavailable", message: error.message };
    case "malformed":
    case "internal":
      return { kind: "malformed", name, line: error.line, message: error.message };
  }
}
