/** Durable Object backend core: statements inside `transactionSync`. */
import { classifyDbError } from "./errors";
import { checkRows, ResultTooLarge } from "./sql";
import { SENTINEL_CHECK } from "./tables";
import type { ExecResult, Row, Stmt } from "./types";

/** The part of `DurableObjectStorage` the backend uses. */
export interface SqlTxnStorage {
  transactionSync<T>(fn: () => T): T;
  sql: { exec(query: string, ...bindings: unknown[]): { toArray(): Row[] } };
}

function exec(storage: SqlTxnStorage, s: Stmt): Row[] {
  return checkRows(s, storage.sql.exec(s.sql, ...s.params).toArray()) as Row[];
}

/**
 * Run all statements in one synchronous transaction. With
 * `requireSentinel`, the sentinel check runs first inside the same
 * transaction and nothing else runs when the table is missing. A statement
 * over its row cap throws inside the transaction, which rolls back, so the
 * result is `result-too-large` and nothing was written.
 */
export function runSql(storage: SqlTxnStorage, stmts: readonly Stmt[], requireSentinel: boolean): ExecResult {
  try {
    const rows = storage.transactionSync(() => {
      if (requireSentinel && exec(storage, SENTINEL_CHECK).length === 0) return null;
      return stmts.map((s) => exec(storage, s));
    });
    if (rows === null) return { ok: false, code: "no-sentinel" };
    return { ok: true, rows, bookmark: null };
  } catch (e) {
    if (e instanceof ResultTooLarge) return { ok: false, code: "result-too-large" };
    return { ok: false, code: classifyDbError(e) };
  }
}
