import { describe, expect, it } from "vitest";
import { runD1 } from "./d1";
import { RateLimiter } from "./limiter-do";
import { runSql } from "./store";
import { TxnStore } from "./store-do";
import { ddlFor } from "./tables";
import { fakeD1, fakeStorage } from "./testing/sqlite";
import type { Stmt } from "./types";

const T = "anomaly_t0_ix";
const ins = (id: number): Stmt => ({ sql: `INSERT INTO ${T} (id, trace, attr, w, grp) VALUES (?, ?, 0, '1', 0)`, params: [id, "1"] });
const read: Stmt = { sql: `SELECT id, trace FROM ${T} ORDER BY id`, params: [] };

describe("runSql (Durable Object core)", () => {
  it("runs statements in one transaction and returns rows per statement", () => {
    const s = fakeStorage();
    const r = runSql(s, [...ddlFor(T), ins(1), read]);
    expect(r).toEqual({ ok: true, rows: [[], [], [], [{ id: 1, trace: "1" }]], bookmark: null });
  });
  it("rolls back on a unique violation", () => {
    const s = fakeStorage();
    runSql(s, [...ddlFor(T), ins(1)]);
    expect(runSql(s, [ins(2), ins(1)])).toEqual({ ok: false, code: "unique-violation" });
    expect(runSql(s, [read])).toMatchObject({ rows: [[{ id: 1 }]] });
  });
  it("maps other errors to internal", () => {
    expect(runSql(fakeStorage(), [{ sql: "SELECT * FROM anomaly_missing", params: [] }])).toEqual({ ok: false, code: "internal" });
  });
});

describe("runD1", () => {
  it("uses a session and returns its bookmark", async () => {
    const r = await runD1(fakeD1(true), [...ddlFor(T), ins(1), read], null);
    expect(r).toEqual({ ok: true, rows: [[], [], [], [{ id: 1, trace: "1" }]], bookmark: "bm-1" });
  });
  it("falls back to the plain binding without withSession", async () => {
    const r = await runD1(fakeD1(false), [...ddlFor(T), read], "b0");
    expect(r).toEqual({ ok: true, rows: [[], [], []], bookmark: null });
  });
  it("rolls back the batch on a unique violation", async () => {
    const db = fakeD1(true);
    await runD1(db, [...ddlFor(T), ins(1)], null);
    expect(await runD1(db, [ins(2), ins(1)], null)).toEqual({ ok: false, code: "unique-violation" });
    expect(await runD1(db, [read], null)).toMatchObject({ rows: [[{ id: 1 }]] });
  });
  it("reports a rejected bookmark as bad-request", async () => {
    expect(await runD1(fakeD1(true), [read], "throw")).toEqual({ ok: false, code: "bad-request" });
  });
});

describe("Durable Object classes", () => {
  it("TxnStore runs statements in its storage", () => {
    const ctx = { storage: fakeStorage() } as unknown as DurableObjectState;
    const store = new TxnStore(ctx, {});
    expect(store.run([...ddlFor(T), ins(3), read])).toMatchObject({ ok: true, rows: [[], [], [], [{ id: 3 }]] });
  });
  it("RateLimiter allows a burst of `rate` then refuses", () => {
    const lim = new RateLimiter({} as DurableObjectState, {});
    const got = Array.from({ length: 4 }, () => lim.take(3));
    expect(got).toEqual([true, true, true, false]);
  });
});
