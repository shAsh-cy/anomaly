/** Map database errors and error codes to responses. */
import type { ErrorCode, TxnResponse } from "./types";

/** Reduce a database exception to a short code; never expose the message. */
export function classifyDbError(e: unknown): "unique-violation" | "internal" {
  const msg = e instanceof Error ? e.message : String(e);
  return msg.includes("UNIQUE constraint failed") ? "unique-violation" : "internal";
}

/** HTTP status for each error code. */
export const HTTP_STATUS: Readonly<Record<ErrorCode, number>> = {
  "bad-request": 400,
  unsupported: 200,
  "unique-violation": 200,
  "rate-limited": 429,
  unauthorized: 401,
  "too-large": 413,
  "no-sentinel": 200,
  "quota-exhausted": 429,
  "result-too-large": 200,
  internal: 500,
};

/**
 * Error response body. `internal` is `info` because the transaction may
 * have committed before the failure; every other code means it did not run
 * or was rolled back.
 */
export function errorBody(code: ErrorCode): TxnResponse {
  return { status: code === "internal" ? "info" : "fail", txn: [], error: code, bookmark: null };
}
