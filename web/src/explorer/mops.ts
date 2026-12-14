/** Short text for micro-operations, shown on transaction cards. */
import type { Mop, Op } from "../gen/types";
import { predText } from "./narrate";

function list(xs: readonly number[] | null): string {
  if (xs === null) return "?";
  return `[${xs.join(" ")}]`;
}

export function mopText(m: Mop): string {
  switch (m.f) {
    case "r":
      return `${m.lock === true ? "fu" : "r"} ${m.id} ${list(m.out)}`;
    case "ap":
      return `ap ${m.id} ${m.tok}`;
    case "mv":
      return `mv ${m.id} ${m.tok} attr=${m.attr}`;
    case "ins":
      return `ins ${m.id} ${m.tok} attr=${m.attr}`;
    case "del":
      return `del ${m.id} ${m.tok}`;
    case "pr": {
      const rows = m.out === null ? "?" : `{${m.out.map((r) => r.id).join(" ")}}`;
      return `pr ${predText(m.pred)} ${rows}`;
    }
    case "agg":
      return `${m.func} ${predText(m.pred)} = ${m.out ?? "?"}`;
    case "ups":
      return `ups ${m.id} ${m.tok} ${list(m.out)}`;
  }
}

/** Micro-operations of a transaction, preferring the completion's results. */
export function txnMops(invoke: Op | undefined, complete: Op | undefined): Mop[] {
  if (complete !== undefined && complete.txn.length > 0) return complete.txn;
  return invoke?.txn ?? [];
}
