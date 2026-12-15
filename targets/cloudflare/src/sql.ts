/**
 * Fixed, parameterised SQLite statements for each micro-operation. Shared
 * by the D1 and Durable Object backends. The table name is the only
 * interpolated value and must have passed `tableAllowed` first.
 */
import { MAX_PR_ROWS } from "./limits";
import type { Mop, Pred, Row, SqlParam, Stmt } from "./types";

/** Raised when a statement returns more rows than its `maxRows`. */
export class ResultTooLarge extends Error {}

/** Throw `ResultTooLarge` when `rows` exceeds the statement's cap. */
export function checkRows(s: Stmt, rows: readonly Row[]): readonly Row[] {
  if (s.maxRows !== undefined && rows.length > s.maxRows) throw new ResultTooLarge("rows");
  return rows;
}

/** `WHERE` clause and parameters for a predicate. */
export function predWhere(p: Pred): Stmt {
  const parts: string[] = [];
  const params: SqlParam[] = [];
  if (p.lo !== undefined) {
    parts.push("attr >= ?");
    params.push(p.lo);
  }
  if (p.hi !== undefined) {
    parts.push("attr <= ?");
    params.push(p.hi);
  }
  if (p.grp !== undefined) {
    parts.push("grp = ?");
    params.push(p.grp);
  }
  return { sql: parts.length === 0 ? "1 = 1" : parts.join(" AND "), params };
}

/**
 * `2^wbit` as a decimal string. Bound as text so that no float rendering is
 * involved; the column's integer affinity stores it as a 64-bit integer.
 */
export function weight(wbit: number): string {
  return (1n << BigInt(wbit)).toString();
}

const APPEND = "trace = trace || ',' || ?";

/** Tokens are bound as text so concatenation never sees a float rendering. */
function tok(t: number): string {
  return String(t);
}

function insertSql(t: string): string {
  return `INSERT INTO ${t} (id, trace, attr, w, grp) VALUES (?, ?, ?, ?, ?)`;
}

/** The single statement that implements one micro-operation on table `t`. */
export function planMop(m: Mop, t: string): Stmt {
  switch (m.f) {
    case "r":
      return { sql: `SELECT trace FROM ${t} WHERE id = ?`, params: [m.id] };
    case "ap":
      return { sql: `UPDATE ${t} SET ${APPEND} WHERE id = ?`, params: [tok(m.tok), m.id] };
    case "mv":
      return { sql: `UPDATE ${t} SET ${APPEND}, attr = ? WHERE id = ?`, params: [tok(m.tok), m.attr, m.id] };
    case "ins":
      return { sql: insertSql(t), params: [m.id, tok(m.tok), m.attr, weight(m.wbit), m.grp] };
    case "del":
      return { sql: `DELETE FROM ${t} WHERE id = ?`, params: [m.id] };
    case "ups":
      return {
        sql: `${insertSql(t)} ON CONFLICT (id) DO UPDATE SET ${APPEND} RETURNING trace`,
        params: [m.id, tok(m.tok), m.attr, weight(m.wbit), m.grp, tok(m.tok)],
      };
    case "pr":
    case "agg":
      return planPredicate(m, t);
  }
}

function planPredicate(m: Extract<Mop, { f: "pr" | "agg" }>, t: string): Stmt {
  const w = predWhere(m.pred);
  // Weights are read back as text: a JavaScript number is not exact above
  // 2^53, and the exact sum is computed with BigInt (results.ts).
  let cols = "CAST(w AS TEXT) AS w";
  if (m.f === "pr") {
    // One row past the cap is fetched so that an oversized result is
    // detected and refused, never returned truncated.
    return {
      sql: `SELECT id, trace, attr FROM ${t} WHERE ${w.sql} ORDER BY id LIMIT ${MAX_PR_ROWS + 1}`,
      params: w.params,
      maxRows: MAX_PR_ROWS,
    };
  }
  if (m.func === "count") cols = "COUNT(*) AS n";
  return { sql: `SELECT ${cols} FROM ${t} WHERE ${w.sql}`, params: w.params };
}
