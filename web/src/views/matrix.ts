/** Matrix lookups. Hosted targets always read "not run" (rule R7). */
import type { Matrix, MatrixStatus } from "../data/schemas";

export const STATUS_TEXT: Record<MatrixStatus, string> = {
  detected: "detected",
  "not-detected": "not detected",
  "not-run": "not run",
  "not-applicable": "n/a",
};

export function cellStatus(m: Matrix, target: string, cls: string, fault: string): MatrixStatus {
  if (m.targets.find((t) => t.id === target)?.hosted === true) return "not-run";
  return m.cells.find((c) => c.target === target && c.class === cls && c.fault === fault)?.status ?? "not-run";
}

export function cellRuns(m: Matrix, target: string, cls: string, fault: string): number | null {
  if (m.targets.find((t) => t.id === target)?.hosted === true) return null;
  return m.cells.find((c) => c.target === target && c.class === cls && c.fault === fault)?.runs ?? null;
}
