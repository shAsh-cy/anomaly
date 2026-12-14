/** D1 backend: one `batch`, which D1 runs as a single transaction. */
import { classifyDbError } from "./errors";
import { checkRows, ResultTooLarge } from "./sql";
import { SENTINEL_CHECK } from "./tables";
import type { ExecResult, Row, Stmt } from "./types";

type Runner = Pick<D1DatabaseSession, "prepare" | "batch">;

/**
 * Open a Sessions API session anchored at the bookmark, or at
 * "first-unconstrained" when there is none. Falls back to the plain binding
 * when `withSession` is not available.
 */
export function openSession(db: D1Database, bookmark: string | null): { run: Runner; bookmark: () => string | null } {
  if (typeof db.withSession !== "function") return { run: db, bookmark: () => null };
  const s = db.withSession(bookmark ?? "first-unconstrained");
  return { run: s, bookmark: () => s.getBookmark() };
}

function prepare(run: Runner, stmts: readonly Stmt[]): D1PreparedStatement[] {
  return stmts.map((s) => run.prepare(s.sql).bind(...s.params));
}

/**
 * Run every statement in one batch and return the rows per statement. With
 * `requireSentinel`, a separate query first checks that the sentinel table
 * exists. It is not in the same transaction as the batch: a sentinel
 * dropped between the two is not detected. Nothing drops it in normal use.
 *
 * Row caps are checked after the batch, which has already committed. A
 * read-only transaction over a cap is `result-too-large` (nothing was
 * written); one with writes is `internal`, whose outcome is unknown.
 */
export async function runD1(
  db: D1Database,
  stmts: readonly Stmt[],
  bookmark: string | null,
  requireSentinel: boolean,
  readOnly = false,
): Promise<ExecResult> {
  let session: ReturnType<typeof openSession>;
  try {
    session = openSession(db, bookmark);
  } catch {
    return { ok: false, code: "bad-request" };
  }
  try {
    if (requireSentinel) {
      const [check] = await session.run.batch<Row>(prepare(session.run, [SENTINEL_CHECK]));
      if (check === undefined || check.results.length === 0) return { ok: false, code: "no-sentinel" };
    }
    const results = await session.run.batch<Row>(prepare(session.run, stmts));
    const rows = results.map((r, i) => {
      const s = stmts[i];
      return s === undefined ? r.results : (checkRows(s, r.results) as Row[]);
    });
    return { ok: true, rows, bookmark: session.bookmark() };
  } catch (e) {
    if (e instanceof ResultTooLarge) return { ok: false, code: readOnly ? "result-too-large" : "internal" };
    return { ok: false, code: classifyDbError(e) };
  }
}
