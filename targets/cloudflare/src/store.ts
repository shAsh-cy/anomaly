/** Durable Object backend core: statements inside `transactionSync`. */
import { classifyDbError } from "./errors";
import { SENTINEL_CHECK } from "./tables";
import type { ExecResult, Row, Stmt } from "./types";

/** The part of `DurableObjectStorage` the backend uses. */
export interface SqlTxnStorage {
  transactionSync<T>(fn: () => T): T;
  sql: { exec(query: string, ...bindings: unknown[]): { toArray(): Row[] } };
}

function exec(storage: SqlTxnStorage, s: Stmt): Row[] {
  return storage.sql.exec(s.sql, ...s.params).toArray();
}

/**
 * Run all statements in one synchronous transaction. With
 * `requireSentinel`, the sentinel check runs first inside the same
 * transaction and nothing else runs when the table is missing.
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
    return { ok: false, code: classifyDbError(e) };
  }
}
