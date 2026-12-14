/** Maximum accepted request body, in bytes. */
export const MAX_BODY_BYTES = 64 * 1024;

/** Maximum number of tables in one request. */
export const MAX_TABLES = 64;

/** Maximum number of micro-operations in one transaction. */
export const MAX_MOPS = 256;

/** Largest accepted weight exponent; `w = 2^wbit` is stored as decimal text. */
export const MAX_WBIT = 4096;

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
