/** Turn a validated request into statements, and statement rows into results. */
import { fillOut } from "./results";
import { planMop } from "./sql";
import { ddlForAll, initDdl, SENTINEL_TABLE } from "./tables";
import type { Mop, Row, Stmt, TxnRequest } from "./types";

/** Statements for one transaction: lazy DDL first, then one per micro-operation. */
export interface Plan {
  stmts: Stmt[];
  /** Number of leading DDL statements whose rows are ignored. */
  ddl: number;
  /** Whether the backend must find the sentinel table before running anything. */
  requireSentinel: boolean;
}

/**
 * An init request is exactly one `ins` of id 0 into the sentinel table
 * (contract section "Sentinel").
 */
export function isInitRequest(req: TxnRequest): boolean {
  const only = req.txn[0];
  return req.txn.length === 1 && only?.f === "ins" && only.id === 0 && req.tables[only.tbl] === SENTINEL_TABLE;
}

/** Build the statement list for a request. */
export function buildPlan(req: TxnRequest): Plan {
  const init = isInitRequest(req);
  const ddl = init ? initDdl(req.tables) : ddlForAll(req.tables);
  const steps = req.txn.map((m) => planMop(m, tableOf(req, m)));
  return { stmts: [...ddl, ...steps], ddl: ddl.length, requireSentinel: !init };
}

function tableOf(req: TxnRequest, m: Mop): string {
  const t = req.tables[m.tbl];
  if (t === undefined) throw new RangeError("tbl");
  return t;
}

/** Echo the transaction with results filled from the per-statement rows. */
export function finish(txn: readonly Mop[], plan: Plan, rows: readonly Row[][]): Mop[] {
  if (rows.length !== plan.stmts.length) throw new RangeError("rows");
  return txn.map((m, i) => fillOut(m, rows[plan.ddl + i] ?? []));
}
