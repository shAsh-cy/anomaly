/** Turn a validated request into statements, and statement rows into results. */
import { fillOut } from "./results";
import { planMop } from "./sql";
import { ddlForAll } from "./tables";
import type { Mop, Row, Stmt, TxnRequest } from "./types";

/** Statements for one transaction: lazy DDL first, then one per micro-operation. */
export interface Plan {
  stmts: Stmt[];
  /** Number of leading DDL statements whose rows are ignored. */
  ddl: number;
}

/** Build the statement list for a request. */
export function buildPlan(req: TxnRequest): Plan {
  const ddl = ddlForAll(req.tables);
  const steps = req.txn.map((m) => planMop(m, tableOf(req, m)));
  return { stmts: [...ddl, ...steps], ddl: ddl.length };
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
