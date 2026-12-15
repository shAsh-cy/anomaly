import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { runD1 } from "./d1";
import { handle, type Deps } from "./handler";
import { MAX_BODY_BYTES, MAX_PR_ROWS } from "./limits";
import { runSql } from "./store";
import { parseAllowlist } from "./tables";
import { fakeD1, fakeStorage } from "./testing/sqlite";
import type { Backend, TxnResponse } from "./types";

interface Case {
  name: string;
  request: Record<string, unknown>;
  response: TxnResponse;
}

const fixture = JSON.parse(
  readFileSync(join(dirname(fileURLToPath(import.meta.url)), "../../../docs/schema/worker-contract.fixture.json"), "utf8"),
) as Case[];

const SECRET = "test-secret";
const URL_TXN = "http://localhost/v1/txn";

function deps(over: Partial<Deps> = {}): Deps {
  const d1 = fakeD1(true);
  const storage = fakeStorage();
  return {
    secret: SECRET,
    allow: parseAllowlist("anomaly_t0,anomaly_t0_ix"),
    limit: () => Promise.resolve(true),
    charge: () => Promise.resolve(true),
    run: (backend, plan, bookmark) =>
      backend === "d1"
        ? runD1(d1, plan.stmts, bookmark, plan.requireSentinel, plan.readOnly)
        : Promise.resolve(runSql(storage, plan.stmts, plan.requireSentinel)),
    ...over,
  };
}

function post(body: unknown, headers: Record<string, string> = {}): Request {
  return new Request(URL_TXN, {
    method: "POST",
    headers: { authorization: `Bearer ${SECRET}`, "content-type": "application/json", ...headers },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
}

function initReq(backend: Backend, tables: string[] = []): Record<string, unknown> {
  return {
    backend,
    tables: ["anomaly_sentinel", ...tables],
    txn: [{ f: "ins", tbl: 0, id: 0, tok: 0, attr: 0, wbit: 0, grp: 0 }],
    bookmark: null,
    level: "serializable",
  };
}

async function initialised(backend: Backend, d: Deps = deps()): Promise<Deps> {
  const res = await handle(post(initReq(backend)), d);
  expect((await res.json<TxnResponse>()).status).toBe("ok");
  return d;
}

const readReq = { backend: "do", tables: ["anomaly_t0"], txn: [{ f: "r", tbl: 0, id: 1, out: null }], bookmark: null, level: "serializable" };

describe("contract fixture", () => {
  it.each(["d1", "do"] as Backend[])("passes every case in order on %s", async (backend) => {
    const d = await initialised(backend);
    for (const c of fixture) {
      const res = await handle(post({ ...c.request, backend }), d);
      const body = await res.json<TxnResponse>();
      expect(res.status, c.name).toBe(200);
      expect({ ...body, bookmark: null }, c.name).toEqual(c.response);
      if (backend === "d1" && body.status === "ok") expect(typeof body.bookmark).toBe("string");
    }
  });
});

describe("rejections", () => {
  async function code(req: Request, d = deps()): Promise<[number, string | null]> {
    const res = await handle(req, d);
    const text = await res.text();
    return [res.status, text === "" ? null : (JSON.parse(text) as TxnResponse).error];
  }
  it("404s other paths and methods with an empty body", async () => {
    expect(await code(new Request("http://localhost/v1/txn", { method: "GET" }))).toEqual([404, null]);
    expect(await code(new Request("http://localhost/v1/other", { method: "POST" }))).toEqual([404, null]);
  });
  it("401s bad or missing auth", async () => {
    expect(await code(post(readReq, { authorization: "Bearer wrong" }))).toEqual([401, "unauthorized"]);
    expect(await code(post(readReq), deps({ secret: undefined }))).toEqual([401, "unauthorized"]);
  });
  it("429s when the limiter refuses", async () => {
    expect(await code(post(readReq), deps({ limit: () => Promise.resolve(false) }))).toEqual([429, "rate-limited"]);
  });
  it("400s non-JSON content types, bad JSON and schema errors", async () => {
    expect(await code(post(readReq, { "content-type": "text/plain" }))).toEqual([400, "bad-request"]);
    expect(await code(post("{"))).toEqual([400, "bad-request"]);
    expect(await code(post({ ...readReq, tables: ["anomaly_zz"] }))).toEqual([400, "bad-request"]);
    expect(await code(post({ ...readReq, extra: true }))).toEqual([400, "bad-request"]);
  });
  it("413s oversize bodies by declared length and by bytes read", async () => {
    expect(await code(post(readReq, { "content-length": String(MAX_BODY_BYTES + 1) }))).toEqual([413, "too-large"]);
    const big = JSON.stringify({ ...readReq, pad: "x".repeat(MAX_BODY_BYTES) });
    expect(await code(post(big))).toEqual([413, "too-large"]);
  });
  it("reports unsupported levels", async () => {
    expect(await code(post({ ...readReq, level: "read-committed" }))).toEqual([200, "unsupported"]);
  });
  it("maps backend failures and corrupt rows without detail", async () => {
    const boom = deps({ run: () => Promise.reject(new Error("secret detail")) });
    expect(await code(post(readReq), boom)).toEqual([500, "internal"]);
    const corrupt = deps({ run: (_b, plan) => Promise.resolve({ ok: true, rows: plan.stmts.map(() => [{ trace: "x" }]), bookmark: null }) });
    expect(await code(post(readReq), corrupt)).toEqual([500, "internal"]);
    const short = deps({ run: () => Promise.resolve({ ok: true, rows: [], bookmark: null }) });
    expect(await code(post(readReq), short)).toEqual([500, "internal"]);
    const failed = deps({ run: () => Promise.resolve({ ok: false, code: "internal" }) });
    const res = await handle(post(readReq), failed);
    expect(await res.json()).toEqual({ status: "info", txn: [], error: "internal", bookmark: null });
  });
});

describe("semantics", () => {
  it("deletes rows, reads them as empty and keeps sums exact", async () => {
    const d = await initialised("do");
    const big = { backend: "do", tables: ["anomaly_t0_ix"], bookmark: null, level: "serializable" };
    const txn = [
      { f: "ins", tbl: 0, id: 1, tok: 1, attr: 5, wbit: 62, grp: 1 },
      { f: "ins", tbl: 0, id: 2, tok: 2, attr: 6, wbit: 0, grp: 1 },
      { f: "mv", tbl: 0, id: 2, tok: 3, attr: 9 },
      { f: "agg", tbl: 0, pred: { lo: 5, hi: 9, grp: 1 }, func: "sum", out: null },
      { f: "del", tbl: 0, id: 1, tok: 4 },
      { f: "r", tbl: 0, id: 1, lock: true, out: null },
      { f: "agg", tbl: 0, pred: { grp: 1 }, func: "count", out: null },
      { f: "pr", tbl: 0, pred: { lo: 9 }, out: null },
    ];
    const body = await (await handle(post({ ...big, txn }), d)).json<TxnResponse>();
    expect(body.status).toBe("ok");
    expect(body.txn.map((m) => ("out" in m ? m.out : undefined))).toEqual([
      undefined, undefined, undefined, "4611686018427387905", undefined, [], "1", [{ id: 2, trace: [2, 3], attr: 9 }],
    ]);
  });
});

describe("sentinel", () => {
  const probe = (backend: Backend): Record<string, unknown> => ({
    backend,
    tables: ["anomaly_sentinel"],
    txn: [{ f: "r", tbl: 0, id: 0, out: null }],
    bookmark: null,
    level: "serializable",
  });
  async function send(body: unknown, d: Deps): Promise<TxnResponse> {
    return (await handle(post(body), d)).json<TxnResponse>();
  }
  it.each(["d1", "do"] as Backend[])("gates every non-init request on %s", async (backend) => {
    const d = deps();
    const none = { status: "fail", txn: [], error: "no-sentinel", bookmark: null };
    expect(await send(probe(backend), d)).toEqual(none);
    expect(await send({ ...readReq, backend }, d)).toEqual(none);
    expect(await send(probe(backend), d)).toEqual(none);
    const first = await send(initReq(backend, ["anomaly_t0_ix"]), d);
    expect(first.status).toBe("ok");
    expect(await send(initReq(backend), d)).toMatchObject({ status: "fail", error: "unique-violation" });
    expect((await send(probe(backend), d)).txn).toEqual([{ f: "r", tbl: 0, id: 0, out: [0] }]);
    const lazy = await send({ ...readReq, backend, tables: ["anomaly_t0"] }, d);
    expect(lazy).toMatchObject({ status: "ok", txn: [{ out: [] }] });
  });
});

describe("daily quota", () => {
  const ins = { backend: "do", tables: ["anomaly_t0_ix"], bookmark: null, level: "serializable", txn: [{ f: "ins", tbl: 0, id: 1, tok: 1, attr: 0, wbit: 0, grp: 0 }] };
  const exhausted = { status: "fail", txn: [], error: "quota-exhausted", bookmark: null };
  it("charges each transaction with its written rows before running it", async () => {
    const charged: [string, number][] = [];
    let ran = 0;
    const d = deps({
      charge: (b, rows) => {
        charged.push([b, rows]);
        return Promise.resolve(true);
      },
      run: () => {
        ran += 1;
        return Promise.resolve({ ok: true, rows: [[], [], []], bookmark: null });
      },
    });
    const res = await handle(post(ins), d);
    expect(res.status).toBe(200);
    expect(charged).toEqual([["do", 2]]);
    expect(ran).toBe(1);
  });
  it("answers 429 quota-exhausted and runs nothing when over a cap", async () => {
    let ran = 0;
    const d = deps({
      charge: () => Promise.resolve(false),
      run: () => {
        ran += 1;
        return Promise.resolve({ ok: true, rows: [], bookmark: null });
      },
    });
    const res = await handle(post(ins), d);
    expect(res.status).toBe(429);
    expect(await res.json()).toEqual(exhausted);
    expect(ran).toBe(0);
  });
  it("fails closed when the quota cannot be checked", async () => {
    const res = await handle(post(ins), deps({ charge: () => Promise.reject(new Error("down")) }));
    expect(res.status).toBe(429);
    expect(await res.json()).toEqual(exhausted);
  });
});

describe("pr row cap", () => {
  const t = ["anomaly_t0"];
  const insAll = Array.from({ length: 64 }, (_, i) => ({ f: "ins", tbl: 0, id: i + 1, tok: i + 1, attr: 0, wbit: 0, grp: 0 }));
  async function filled(backend: Backend, rows: number): Promise<Deps> {
    const d = await initialised(backend);
    for (let start = 0; start < rows; start += 64) {
      const txn = insAll.slice(0, Math.min(64, rows - start)).map((m, i) => ({ ...m, id: start + i + 1, tok: start + i + 1 }));
      const r = await handle(post({ backend, tables: t, txn, bookmark: null, level: "serializable" }), d);
      expect((await r.json<TxnResponse>()).status).toBe("ok");
    }
    return d;
  }
  const pr = { f: "pr", tbl: 0, pred: {}, out: null };
  it.each(["d1", "do"] as Backend[])("returns exactly the cap on %s", async (backend) => {
    const d = await filled(backend, MAX_PR_ROWS);
    const body = await (await handle(post({ backend, tables: t, txn: [pr], bookmark: null, level: "serializable" }), d)).json<TxnResponse>();
    expect(body.status).toBe("ok");
    expect((body.txn[0] as { out: unknown[] }).out).toHaveLength(MAX_PR_ROWS);
  });
  it.each(["d1", "do"] as Backend[])("refuses a read-only pr over the cap on %s", async (backend) => {
    const d = await filled(backend, MAX_PR_ROWS + 1);
    const res = await handle(post({ backend, tables: t, txn: [pr], bookmark: null, level: "serializable" }), d);
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ status: "fail", txn: [], error: "result-too-large", bookmark: null });
  });
  it("rolls back writes on do and reports info on d1 when a pr is over the cap", async () => {
    const write = { f: "ap", tbl: 0, id: 1, tok: 9999 };
    const read = { f: "r", tbl: 0, id: 1, out: null };
    const ddo = await filled("do", MAX_PR_ROWS + 1);
    const res = await handle(post({ backend: "do", tables: t, txn: [write, pr], bookmark: null, level: "serializable" }), ddo);
    expect(await res.json()).toEqual({ status: "fail", txn: [], error: "result-too-large", bookmark: null });
    const after = await (await handle(post({ backend: "do", tables: t, txn: [read], bookmark: null, level: "serializable" }), ddo)).json<TxnResponse>();
    expect(after.txn).toEqual([{ ...read, out: [1] }]);
    const dd1 = await filled("d1", MAX_PR_ROWS + 1);
    const r1 = await handle(post({ backend: "d1", tables: t, txn: [write, pr], bookmark: null, level: "serializable" }), dd1);
    expect(r1.status).toBe(500);
    expect(await r1.json()).toEqual({ status: "info", txn: [], error: "internal", bookmark: null });
  });
});

describe("sentinel writes", () => {
  it.each(["d1", "do"] as Backend[])("rejects deleting the sentinel row on %s", async (backend) => {
    const d = await initialised(backend);
    const del = { backend, tables: ["anomaly_sentinel"], txn: [{ f: "del", tbl: 0, id: 0, tok: 1 }], bookmark: null, level: "serializable" };
    const res = await handle(post(del), d);
    expect(res.status).toBe(400);
    const probe = { backend, tables: ["anomaly_sentinel"], txn: [{ f: "r", tbl: 0, id: 0, out: null }], bookmark: null, level: "serializable" };
    expect((await (await handle(post(probe), d)).json<TxnResponse>()).txn).toEqual([{ ...probe.txn[0], out: [0] }]);
  });
});
