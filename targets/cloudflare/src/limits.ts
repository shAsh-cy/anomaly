/** Maximum accepted request body, in bytes. */
export const MAX_BODY_BYTES = 64 * 1024;

/**
 * Absolute cap on tables in one request. A request is also refused when it
 * names more tables than the allowlist holds (sentinel included).
 */
export const MAX_TABLES = 16;

/** Maximum number of micro-operations in one transaction (the history default). */
export const MAX_MOPS = 64;

/**
 * Maximum rows one `pr` may return. A larger result is refused, never
 * truncated (contract section "Limits and quotas").
 */
export const MAX_PR_ROWS = 1000;

/** Rows written per backend per UTC day before requests are refused. */
export const DAILY_ROWS_WRITTEN = 10_000;

/** Admitted transactions per backend per UTC day before requests are refused. */
export const DAILY_REQUESTS = 10_000;

/**
 * Largest accepted weight exponent (ADR 0013): `w = 2^wbit` is a `BIGINT`
 * and the weights of one group sum to less than 2^63.
 */
export const MAX_WBIT = 62;

/** Maximum length of a D1 bookmark or level string. */
export const MAX_SHORT_STRING = 1024;

/** Largest accepted bearer token, in characters. */
export const MAX_TOKEN_CHARS = 512;

/** Default transactions per second per token. */
export const DEFAULT_RATE_PER_SEC = 5;

/** Upper bound for a configured rate. */
export const MAX_RATE_PER_SEC = 1000;

/** Whether a declared content length is acceptable. */
export function bodyLengthOk(header: string | null): boolean {
  if (header === null) return false;
  const n = Number(header);
  return Number.isInteger(n) && n >= 0 && n <= MAX_BODY_BYTES;
}

/** Parse the configured rate; anything invalid falls back to the default. */
export function parseRate(raw: string | undefined): number {
  if (raw === undefined || !/^[0-9]{1,4}$/.test(raw)) return DEFAULT_RATE_PER_SEC;
  const n = Number(raw);
  return n >= 1 && n <= MAX_RATE_PER_SEC ? n : DEFAULT_RATE_PER_SEC;
}
