/** Token bucket used by the per-token rate limiter. Pure, for testing. */

/** Bucket state: available tokens and the time they were computed, in ms. */
export interface Bucket {
  tokens: number;
  at: number;
}

/**
 * Try to take one token. Capacity and refill are both `rate` per second,
 * so a client may burst up to `rate` transactions and then sustain `rate`
 * per second.
 */
export function take(b: Bucket | undefined, now: number, rate: number): { ok: boolean; next: Bucket } {
  const elapsed = b === undefined ? 0 : Math.max(0, now - b.at);
  const start = b === undefined ? rate : b.tokens;
  const tokens = Math.min(rate, start + (elapsed / 1000) * rate);
  if (tokens >= 1) return { ok: true, next: { tokens: tokens - 1, at: now } };
  return { ok: false, next: { tokens, at: now } };
}
