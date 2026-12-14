/** D1 backend: one `batch`, which D1 runs as a single transaction. */
import { classifyDbError } from "./errors";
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

/** Run every statement in one batch and return the rows per statement. */
export async function runD1(db: D1Database, stmts: readonly Stmt[], bookmark: string | null): Promise<ExecResult> {
  let session: ReturnType<typeof openSession>;
  try {
    session = openSession(db, bookmark);
  } catch {
    return { ok: false, code: "bad-request" };
  }
  try {
    const prepared = stmts.map((s) => session.run.prepare(s.sql).bind(...s.params));
    const results = await session.run.batch<Row>(prepared);
    return { ok: true, rows: results.map((r) => r.results), bookmark: session.bookmark() };
  } catch (e) {
    return { ok: false, code: classifyDbError(e) };
  }
}
