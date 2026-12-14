import { describe, expect, it } from "vitest";
import { depsFromEnv, type Env, QUOTA_NAME, STORE_NAME } from "./env";
import worker from "./index";
import { fakeD1 } from "./testing/sqlite";

function ns(method: string, impl: (...a: unknown[]) => unknown): { names: string[]; ns: unknown } {
  const names: string[] = [];
  return {
    names,
    ns: {
      idFromName: (n: string) => {
        names.push(n);
        return n;
      },
      get: () => ({ [method]: impl }),
    },
  };
}

function env(): { env: Env; limiterNames: string[]; storeNames: string[]; quotaNames: string[] } {
  const lim = ns("take", (rate) => rate === 7);
  const store = ns("run", () => ({ ok: true, rows: [], bookmark: null }));
  const quota = ns("charge", (backend, rows) => backend === "d1" && rows === 3);
  const e = {
    DB: fakeD1(true),
    STORE: store.ns,
    LIMITER: lim.ns,
    QUOTA: quota.ns,
    WORKER_SECRET: "s",
    TABLE_ALLOWLIST: "anomaly_t0",
    RATE_LIMIT_PER_SEC: "7",
  } as unknown as Env;
  return { env: e, limiterNames: lim.names, storeNames: store.names, quotaNames: quota.names };
}

describe("depsFromEnv", () => {
  it("wires the limiter by key with the configured rate", async () => {
    const e = env();
    const d = depsFromEnv(e.env);
    expect(await d.limit("abc")).toBe(true);
    expect(e.limiterNames).toEqual(["abc"]);
    expect(d.allow.has("anomaly_t0")).toBe(true);
  });
  it("charges the single quota object", async () => {
    const e = env();
    const d = depsFromEnv(e.env);
    expect(await d.charge("d1", 3)).toBe(true);
    expect(await d.charge("do", 3)).toBe(false);
    expect(e.quotaNames).toEqual([QUOTA_NAME, QUOTA_NAME]);
  });
  it("routes do to the single store object and d1 to the binding", async () => {
    const e = env();
    const d = depsFromEnv(e.env);
    expect(await d.run("do", { stmts: [], ddl: 0, requireSentinel: true, readOnly: true, rowsWritten: 0 }, null)).toEqual({ ok: true, rows: [], bookmark: null });
    expect(e.storeNames).toEqual([STORE_NAME]);
    expect(await d.run("d1", { stmts: [{ sql: "SELECT 1 AS x", params: [] }], ddl: 0, requireSentinel: false, readOnly: true, rowsWritten: 0 }, null)).toMatchObject({ ok: true, rows: [[{ x: 1 }]] });
  });
  it("serves requests through the default export", async () => {
    const res = await worker.fetch(new Request("http://localhost/"), env().env);
    expect(res.status).toBe(404);
  });
});
