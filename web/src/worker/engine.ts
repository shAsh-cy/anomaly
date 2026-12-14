/**
 * Worker-side request handling, independent of the worker global so it can
 * be tested: read the source in chunks, run the WASM checker, validate its
 * report and attach the operations the report refers to.
 */
import { validate } from "../data/guard";
import { reportCheck } from "../data/report";
import { excerpt, reportOps } from "../history/ops";
import type { CheckRequestOptions, FromWorker, ToWorker } from "./protocol";
import { wasmError } from "./protocol";
import { readChunked, type SliceableBlob } from "./read";

/** The WASM `check(input, options_json)` export. */
export type CheckFn = (input: string, optionsJson: string) => string;

export function optionsJson(o: CheckRequestOptions): string {
  return JSON.stringify(
    o.stepBudget === null ? { max_bytes: o.maxBytes } : { max_bytes: o.maxBytes, step_budget: o.stepBudget },
  );
}

function isBlob(source: SliceableBlob | string): source is SliceableBlob {
  return typeof source !== "string";
}

export async function handleCheck(
  req: ToWorker,
  check: CheckFn,
  post: (msg: FromWorker) => void,
): Promise<void> {
  const { id, options } = req;
  const size = isBlob(req.source) ? req.source.size : new TextEncoder().encode(req.source).length;
  if (size > options.maxBytes) {
    post({
      type: "error",
      id,
      error: { kind: "too-large", line: 0, message: `input is ${size} bytes, the cap is ${options.maxBytes} bytes` },
    });
    return;
  }
  let text: string;
  if (isBlob(req.source)) {
    try {
      text = await readChunked(req.source, (loaded, total) => {
        post({ type: "progress", id, stage: "reading", loaded, total });
      });
    } catch {
      post({ type: "error", id, error: { kind: "malformed", line: 0, message: "the file could not be read" } });
      return;
    }
  } else {
    text = req.source;
  }
  post({ type: "progress", id, stage: "checking", loaded: size, total: size });

  let raw: string;
  try {
    raw = check(text, optionsJson(options));
  } catch (e) {
    const message = e instanceof Error ? e.message : "the checker stopped unexpectedly";
    post({ type: "error", id, error: { kind: "internal", line: 0, message } });
    return;
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    post({ type: "error", id, error: { kind: "internal", line: 0, message: "the checker returned invalid JSON" } });
    return;
  }
  const err = wasmError(parsed);
  if (err !== null) {
    post({ type: "error", id, error: err });
    return;
  }
  const report = validate(reportCheck, parsed, "report");
  if (!report.ok) {
    post({ type: "error", id, error: { kind: "internal", line: 0, message: report.error } });
    return;
  }
  const ex = excerpt(text, reportOps(report.value));
  post({
    type: "result",
    id,
    result: { report: report.value, tables: ex.header?.tables ?? [], ops: [...ex.ops.values()] },
  });
}
