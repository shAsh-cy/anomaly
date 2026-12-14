/** Wire types shared with the Rust side, plus Worker request and response shapes. */
import type { Mop, Pred, PredRow } from "../../../web/src/gen/types";

export type { Mop, Pred, PredRow };

/** Storage backend selected by the request. */
export type Backend = "d1" | "do";

/** A validated `POST /v1/txn` request. */
export interface TxnRequest {
  backend: Backend;
  tables: string[];
  txn: Mop[];
  bookmark: string | null;
  level: string;
}

/** Short error codes from `docs/schema/worker-contract.md`. */
export type ErrorCode =
  | "bad-request"
  | "unsupported"
  | "unique-violation"
  | "rate-limited"
  | "unauthorized"
  | "too-large"
  | "no-sentinel"
  | "quota-exhausted"
  | "result-too-large"
  | "internal";

/** Body of every JSON response. */
export interface TxnResponse {
  status: "ok" | "fail" | "info";
  txn: Mop[];
  error: ErrorCode | null;
  bookmark: string | null;
}

/** A value bound to a SQL parameter. */
export type SqlParam = string | number;

/** A parameterised SQL statement. */
export interface Stmt {
  sql: string;
  params: SqlParam[];
  /** When set, more rows than this make the whole transaction fail. */
  maxRows?: number;
}

/** A row as returned by D1 or Durable Object SQL storage. */
export type Row = Record<string, string | number | null | ArrayBuffer>;

/** Outcome of running a planned transaction on a backend. */
export type ExecResult =
  | { ok: true; rows: Row[][]; bookmark: string | null }
  | { ok: false; code: "unique-violation" | "internal" | "bad-request" | "no-sentinel" | "result-too-large" };
