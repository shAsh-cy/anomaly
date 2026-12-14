/** Maximum accepted request body, in bytes. */
export const MAX_BODY_BYTES = 64 * 1024;

/** Whether a declared content length is acceptable. */
export function bodyLengthOk(header: string | null): boolean {
  if (header === null) return false;
  const n = Number(header);
  return Number.isInteger(n) && n >= 0 && n <= MAX_BODY_BYTES;
}
