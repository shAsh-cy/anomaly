/**
 * Daily quotas per backend: rows written and admitted transactions per UTC
 * day, kept in Durable Object SQL storage so that eviction, restarts and
 * different tokens share one count. Pure over the storage, for testing.
 */
import { DAILY_REQUESTS, DAILY_ROWS_WRITTEN } from "./limits";
import type { SqlTxnStorage } from "./store";
import type { Backend } from "./types";

/** Daily limits. */
export interface Caps {
  rows: number;
  requests: number;
}

/** The limits in `limits.ts`. */
export const DAILY_CAPS: Caps = { rows: DAILY_ROWS_WRITTEN, requests: DAILY_REQUESTS };

/** UTC day key, for example `2026-12-14`. */
export function utcDay(now: number): string {
  return new Date(now).toISOString().slice(0, 10);
}

const SCHEMA =
  "CREATE TABLE IF NOT EXISTS quota (day TEXT NOT NULL, backend TEXT NOT NULL, " +
  "rows INTEGER NOT NULL, requests INTEGER NOT NULL, PRIMARY KEY (day, backend))";

/**
 * Charge one request and `rows` written rows to `backend` for `day`, if
 * both stay within `caps`. Returns false, charging nothing, otherwise.
 * Throws on storage errors; callers treat that as a refusal.
 */
export function chargeQuota(storage: SqlTxnStorage, backend: Backend, rows: number, day: string, caps: Caps = DAILY_CAPS): boolean {
  if (!Number.isSafeInteger(rows) || rows < 0) throw new RangeError("rows");
  return storage.transactionSync(() => {
    storage.sql.exec(SCHEMA).toArray();
    storage.sql.exec("DELETE FROM quota WHERE day <> ?", day).toArray();
    const cur = storage.sql.exec("SELECT rows, requests FROM quota WHERE day = ? AND backend = ?", day, backend).toArray()[0];
    const usedRows = Number(cur?.rows ?? 0);
    const usedRequests = Number(cur?.requests ?? 0);
    if (usedRows + rows > caps.rows || usedRequests + 1 > caps.requests) return false;
    storage.sql.exec(
      "INSERT INTO quota (day, backend, rows, requests) VALUES (?, ?, ?, 1) " +
        "ON CONFLICT (day, backend) DO UPDATE SET rows = rows + excluded.rows, requests = requests + 1",
      day,
      backend,
      rows,
    ).toArray();
    return true;
  });
}
