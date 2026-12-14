// Cases run by test-dev.sh against a live `wrangler dev`. Plain Node, no deps.
import { readFileSync } from "node:fs";
import { isDeepStrictEqual } from "node:util";

const base = process.env.BASE_URL;
const secret = process.env.WORKER_SECRET_VALUE;
const fixture = JSON.parse(readFileSync(process.env.FIXTURE, "utf8"));
const MAX = 65536;
const PACE_MS = 250; // below the default 5 per second
let passed = 0;
const failed = [];

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function check(name, ok, detail) {
  if (ok) {
    passed += 1;
    console.log(`PASS ${name}`);
  } else {
    failed.push(name);
    console.log(`FAIL ${name}: ${detail}`);
  }
}

async function call(body, opts = {}) {
  await sleep(opts.noPace ? 0 : PACE_MS);
  const headers = { "content-type": "application/json", ...(opts.headers ?? {}) };
  if (opts.auth !== null) headers.authorization = `Bearer ${opts.auth ?? secret}`;
  const init = { method: opts.method ?? "POST", headers };
  if (init.method === "POST") init.body = typeof body === "string" || body instanceof ReadableStream ? body : JSON.stringify(body);
  if (body instanceof ReadableStream) init.duplex = "half";
  const res = await fetch(`${base}${opts.path ?? "/v1/txn"}`, init);
  const text = await res.text();
  const cors = [...res.headers.keys()].filter((k) => k.startsWith("access-control"));
  return { status: res.status, text, json: text === "" ? null : JSON.parse(text), cors };
}

function req(backend, tables, txn, extra = {}) {
  return { backend, tables, txn, bookmark: null, level: "serializable", ...extra };
}

async function expectError(name, res, status, code) {
  const r = await res;
  const ok = r.status === status && r.json?.error === code && r.json?.status !== "ok" && r.cors.length === 0;
  check(name, ok, `got ${r.status} ${r.text.slice(0, 120)}`);
}

const NO_SENTINEL = { status: "fail", txn: [], error: "no-sentinel", bookmark: null };
const probe = (backend) => req(backend, ["anomaly_sentinel"], [{ f: "r", tbl: 0, id: 0, out: null }]);
const initReq = (backend) =>
  req(backend, ["anomaly_sentinel", "anomaly_t0", "anomaly_t1_ix"], [{ f: "ins", tbl: 0, id: 0, tok: 0, attr: 0, wbit: 0, grp: 0 }]);

async function sentinelCases(backend) {
  for (const [name, body] of [
    ["probe", probe(backend)],
    ["workload read", req(backend, ["anomaly_t0"], [{ f: "r", tbl: 0, id: 1, out: null }])],
    ["probe again (not created lazily)", probe(backend)],
  ]) {
    const r = await call(body);
    check(`${backend} fresh state: ${name} is no-sentinel`, r.status === 200 && isDeepStrictEqual(r.json, NO_SENTINEL), `got ${r.status} ${r.text}`);
  }
  const init = await call(initReq(backend));
  check(`${backend} init request`, r200(init) && init.json.status === "ok", `got ${init.status} ${init.text}`);
  const again = await call(initReq(backend));
  check(`${backend} repeated init is unique-violation`, r200(again) && again.json.error === "unique-violation", `got ${again.status} ${again.text}`);
  const p = await call(probe(backend));
  check(`${backend} probe after init reads [0]`, r200(p) && isDeepStrictEqual(p.json.txn[0]?.out, [0]), `got ${p.status} ${p.text}`);
}

function r200(r) {
  return r.status === 200 && r.json !== null && r.cors.length === 0;
}

async function fixtureCases(backend) {
  let bookmark = null;
  for (const c of fixture) {
    const r = await call({ ...c.request, backend });
    const got = r.json === null ? null : { ...r.json, bookmark: null };
    let ok = r.status === 200 && isDeepStrictEqual(got, c.response) && r.cors.length === 0;
    if (backend === "d1" && r.json?.status === "ok") ok &&= typeof r.json.bookmark === "string";
    if (backend === "do") ok &&= r.json?.bookmark === null;
    if (typeof r.json?.bookmark === "string") bookmark = r.json.bookmark;
    check(`${backend} fixture: ${c.name}`, ok, `got ${r.status} ${r.text}`);
  }
  return bookmark;
}

async function semanticCases(backend, bookmark) {
  const t = ["anomaly_t1_ix"];
  const txn = [
    { f: "ins", tbl: 0, id: 10, tok: 100, attr: 4, wbit: 60, grp: 2 },
    { f: "ups", tbl: 0, id: 11, tok: 101, attr: 5, wbit: 61, grp: 2, out: null },
    { f: "ups", tbl: 0, id: 11, tok: 102, attr: 5, wbit: 61, grp: 2, out: null },
    { f: "mv", tbl: 0, id: 10, tok: 103, attr: 7 },
    { f: "agg", tbl: 0, pred: { lo: 4, hi: 7, grp: 2 }, func: "sum", out: null },
    { f: "agg", tbl: 0, pred: { grp: 2 }, func: "count", out: null },
    { f: "del", tbl: 0, id: 10, tok: 104 },
    { f: "r", tbl: 0, id: 10, lock: true, out: null },
    { f: "pr", tbl: 0, pred: { lo: 0 }, out: null },
  ];
  const r = await call(req(backend, t, txn, { bookmark }));
  const outs = r.json?.txn?.map((m) => m.out);
  const want = [undefined, [101], [101, 102], undefined, String((1n << 60n) + (1n << 61n)), "2", undefined, [], [{ id: 11, trace: [101, 102], attr: 5 }]];
  check(`${backend} semantics: ups, mv, del, exact sum, count`, r.status === 200 && isDeepStrictEqual(outs, want), `got ${r.status} ${r.text}`);
}

async function negativeCases() {
  const good = req("do", ["anomaly_t0"], [{ f: "r", tbl: 0, id: 1, out: null }]);
  const wrongPath = await call(good, { path: "/v1/other" });
  check("wrong path is 404 with empty body", wrongPath.status === 404 && wrongPath.text === "", `got ${wrongPath.status}`);
  const get = await call(null, { method: "GET" });
  check("GET is 404 with empty body", get.status === 404 && get.text === "", `got ${get.status}`);
  await expectError("bad auth", call(good, { auth: "wrong" }), 401, "unauthorized");
  await expectError("missing auth", call(good, { auth: null }), 401, "unauthorized");
  await expectError("wrong content type", call(good, { headers: { "content-type": "text/plain" } }), 400, "bad-request");
  await expectError("oversize body", call({ ...good, pad: "x".repeat(MAX) }), 413, "too-large");
  const chunks = new ReadableStream({
    start(c) {
      for (let i = 0; i < 5; i++) c.enqueue(new TextEncoder().encode("x".repeat(20000)));
      c.close();
    },
  });
  await expectError("oversize chunked body without content-length", call(chunks), 413, "too-large");
  await expectError("bad table name", call({ ...good, tables: ["anomaly_x; DROP TABLE y"] }), 400, "bad-request");
  await expectError("table not in allowlist", call({ ...good, tables: ["anomaly_zz"] }), 400, "bad-request");
  await expectError("unknown request field", call({ ...good, extra: 1 }), 400, "bad-request");
  await expectError("unknown mop field", call({ ...good, txn: [{ f: "r", tbl: 0, id: 1, out: null, sql: "x" }] }), 400, "bad-request");
  await expectError("tbl out of range", call({ ...good, txn: [{ f: "r", tbl: 1, id: 1, out: null }] }), 400, "bad-request");
  await expectError("unsafe integer id", call(JSON.stringify(good).replace('"id":1', '"id":9007199254740993')), 400, "bad-request");
  await expectError("invalid JSON", call("{"), 400, "bad-request");
  await expectError("more than 64 micro-operations", call({ ...good, txn: Array.from({ length: 65 }, () => good.txn[0]) }), 400, "bad-request");
  await expectError("more tables than the allowlist", call({ ...good, tables: Array.from({ length: 10 }, () => "anomaly_t0") }), 400, "bad-request");
  await expectError("write to the sentinel", call(req("do", ["anomaly_sentinel"], [{ f: "del", tbl: 0, id: 0, tok: 1 }])), 400, "bad-request");
  await expectError("unsupported level", call({ ...good, level: "read-committed" }), 200, "unsupported");
}

async function rateLimitCase() {
  await sleep(1500);
  const good = req("do", ["anomaly_t0"], [{ f: "r", tbl: 0, id: 1, out: null }]);
  const rs = await Promise.all(Array.from({ length: 15 }, () => call(good, { noPace: true })));
  const limited = rs.filter((r) => r.status === 429 && r.json?.error === "rate-limited").length;
  const ok = rs.filter((r) => r.status === 200).length;
  check("burst of 15 is rate limited at 5 per second", limited >= 1 && ok >= 1 && ok + limited === 15, `ok=${ok} limited=${limited}`);
  await sleep(1500);
}

for (const backend of ["d1", "do"]) {
  await sentinelCases(backend);
  const bm = await fixtureCases(backend);
  await semanticCases(backend, bm);
}
await negativeCases();
await rateLimitCase();
console.log(`${passed} passed, ${failed.length} failed`);
process.exit(failed.length === 0 ? 0 : 1);
