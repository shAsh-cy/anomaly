/** Durable Object backend core: statements inside `transactionSync`. */
import { classifyDbError } from "./errors";
import type { ExecResult, Row, Stmt } from "./types";

/** The part of `DurableObjectStorage` the backend uses. */
export interface SqlTxnStorage {
  transactionSync<T>(fn: () => T): T;
  sql: { exec(query: string, ...bindings: unknown[]): { toArray(): Row[] } };
}

/** Run all statements in one synchronous transaction. */
export function runSql(storage: SqlTxnStorage, stmts: readonly Stmt[]): ExecResult {
  try {
    const rows = storage.transactionSync(() => stmts.map((s) => storage.sql.exec(s.sql, ...s.params).toArray()));
    return { ok: true, rows, bookmark: null };
  } catch (e) {
    return { ok: false, code: classifyDbError(e) };
  }
}
