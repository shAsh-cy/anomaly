/**
 * Fakes of the D1 binding and Durable Object SQL storage backed by Node's
 * built-in SQLite, so backend code runs real SQL in unit tests.
 */
import { DatabaseSync, type SQLInputValue } from "node:sqlite";
import type { SqlTxnStorage } from "../store";
import type { Row } from "../types";

type Bindable = SQLInputValue;

function all(db: DatabaseSync, sql: string, params: readonly unknown[]): Row[] {
  return db.prepare(sql).all(...(params as Bindable[])) as Row[];
}

function inTxn<T>(db: DatabaseSync, fn: () => T): T {
  db.exec("BEGIN");
  try {
    const out = fn();
    db.exec("COMMIT");
    return out;
  } catch (e) {
    db.exec("ROLLBACK");
    throw e;
  }
}

/** A fake `ctx.storage` with `transactionSync` and `sql.exec`. */
export function fakeStorage(db = new DatabaseSync(":memory:")): SqlTxnStorage {
  return {
    transactionSync: (fn) => inTxn(db, fn),
    sql: { exec: (sql, ...params) => ({ toArray: () => all(db, sql, params) }) },
  };
}

interface FakeStmt {
  sql: string;
  params: unknown[];
  bind(...values: unknown[]): FakeStmt;
}

function stmt(sql: string, params: unknown[] = []): FakeStmt {
  return { sql, params, bind: (...values) => stmt(sql, values) };
}

/** A fake D1 binding; `sessions` toggles `withSession` support. */
export function fakeD1(sessions: boolean, db = new DatabaseSync(":memory:")): D1Database {
  let seq = 0;
  const base = {
    prepare: (sql: string) => stmt(sql),
    batch: (stmts: FakeStmt[]) => {
      const out = inTxn(db, () => stmts.map((s) => ({ results: all(db, s.sql, s.params) })));
      seq += 1;
      return Promise.resolve(out);
    },
  };
  const withSession = (anchor: string) => {
    if (anchor === "throw") throw new Error("bad bookmark");
    return { ...base, getBookmark: () => `bm-${seq}` };
  };
  return (sessions ? { ...base, withSession } : base) as unknown as D1Database;
}
