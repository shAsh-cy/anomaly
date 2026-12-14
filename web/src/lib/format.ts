/** Formats a duration in nanoseconds for display. */
export function formatNanos(nanos: number): string {
  if (nanos < 1_000) return `${nanos} ns`;
  if (nanos < 1_000_000) return `${(nanos / 1_000).toFixed(1)} us`;
  if (nanos < 1_000_000_000) return `${(nanos / 1_000_000).toFixed(1)} ms`;
  return `${(nanos / 1_000_000_000).toFixed(2)} s`;
}
