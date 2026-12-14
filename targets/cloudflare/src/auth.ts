/** Bearer secret check: both sides are hashed, then compared in constant time. */
import { MAX_TOKEN_CHARS } from "./limits";

const BEARER_RE = /^Bearer ([\x21-\x7e]+)$/;

/** The token from an `Authorization` header, or null. */
export function bearerToken(header: string | null): string | null {
  if (header === null || header.length > MAX_TOKEN_CHARS + 7) return null;
  const m = BEARER_RE.exec(header);
  return m?.[1] ?? null;
}

/** SHA-256 digest of a UTF-8 string. */
export async function sha256(s: string): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s)));
}

/** Compare two byte arrays without an early exit on the first difference. */
export function constantTimeEqual(a: Uint8Array, b: Uint8Array): boolean {
  let diff = a.length ^ b.length;
  const n = Math.max(a.length, b.length);
  for (let i = 0; i < n; i++) diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  return diff === 0;
}

/** Hex encoding, used to key the rate limiter by token digest. */
export function hex(bytes: Uint8Array): string {
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/**
 * Check the presented header against the configured secret. Returns the
 * token digest in hex on success, null otherwise. An empty or missing
 * secret rejects every request.
 */
export async function authorize(header: string | null, secret: string | undefined): Promise<string | null> {
  const token = bearerToken(header);
  const expected = await sha256(secret ?? "");
  const presented = await sha256(token ?? "");
  const ok = constantTimeEqual(expected, presented);
  if (!ok || token === null || secret === undefined || secret === "") return null;
  return hex(presented);
}
