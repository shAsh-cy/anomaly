import type { Stmt } from "./types";

/** Every workload table name must match this pattern. */
export const TABLE_RE = /^anomaly_[a-z0-9_]{1,40}$/;

/** The sentinel table, always allowed and created on first use. */
export const SENTINEL_TABLE = "anomaly_sentinel";

/** Parse the comma-separated allowlist; names failing the pattern are dropped. */
export function parseAllowlist(raw: string | undefined): Set<string> {
  const out = new Set<string>([SENTINEL_TABLE]);
  for (const part of (raw ?? "").split(",")) {
    const name = part.trim();
    if (TABLE_RE.test(name)) out.add(name);
  }
  return out;
}

/** Whether a table name is valid and allowlisted. */
export function tableAllowed(name: string, allow: ReadonlySet<string>): boolean {
  return TABLE_RE.test(name) && allow.has(name);
}

/** Whether a table carries the secondary index on `attr`. */
export function isIndexed(name: string): boolean {
  return name.endsWith("_ix");
}

/**
 * Idempotent DDL for one table. The name must already have passed
 * `tableAllowed`; it is the only value interpolated into SQL.
 */
export function ddlFor(name: string): Stmt[] {
  const create: Stmt = {
    sql:
      `CREATE TABLE IF NOT EXISTS ${name} (id INTEGER PRIMARY KEY, trace TEXT NOT NULL, ` +
      "attr INTEGER NOT NULL, w BIGINT NOT NULL, grp INTEGER NOT NULL)",
    params: [],
  };
  if (!isIndexed(name)) return [create];
  return [create, { sql: `CREATE INDEX IF NOT EXISTS ${name}_attr ON ${name} (attr)`, params: [] }];
}

/**
 * Lazy DDL for the workload tables of a request. The sentinel is never
 * created here; only an init request creates it (see `initDdl`).
 */
export function ddlForAll(names: readonly string[]): Stmt[] {
  return [...new Set(names)].filter((n) => n !== SENTINEL_TABLE).flatMap(ddlFor);
}

/** DDL for an init request: the sentinel first, then the other tables. */
export function initDdl(names: readonly string[]): Stmt[] {
  return [...ddlFor(SENTINEL_TABLE), ...ddlForAll(names)];
}

/** Query that returns one row when the sentinel table exists. */
export const SENTINEL_CHECK: Stmt = {
  sql: "SELECT 1 AS present FROM sqlite_master WHERE type = 'table' AND name = ?",
  params: [SENTINEL_TABLE],
};
