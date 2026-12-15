/**
 * Worker-side request handling, independent of the worker global so it can
 * be tested: read the source in chunks, run the WASM checker, validate its
 * report and attach the operations the report refers to.
 */
import { validate } from "../data/guard";
import { reportCheck } from "../data/report";
import { excerpt, reportOps } from "../history/ops";
import type { CheckRequest, CheckRequestOptions, FromWorker } from "./protocol";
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

/** Counts the checks of one module instance and times each. */
export class CheckTimer {
  private count = 0;
  constructor(private readonly now: () => number = () => performance.now()) {}

  run(check: CheckFn, input: string, options: string): { raw: string; checkMs: number; checkNumber: number } {
    const t0 = this.now();
    const raw = check(input, options);
    this.count += 1;
    return { raw, checkMs: this.now() - t0, checkNumber: this.count };
  }
}

export async function handleCheck(
  req: CheckRequest,
  check: CheckFn,
  post: (msg: FromWorker) => void,
  timer: CheckTimer = new CheckTimer(),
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
  let timing: { checkMs: number; checkNumber: number };
  try {
    const run = timer.run(check, text, optionsJson(options));
    raw = run.raw;
    timing = { checkMs: run.checkMs, checkNumber: run.checkNumber };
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
    result: { report: report.value, timing, tables: ex.header?.tables ?? [], ops: [...ex.ops.values()] },
  });
}
