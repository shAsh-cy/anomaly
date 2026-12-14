import { describe, expect, it } from "vitest";
import { chargeQuota, DAILY_CAPS, utcDay } from "./quota";
import type { SqlTxnStorage } from "./store";
import { fakeStorage } from "./testing/sqlite";

const DAY = "2026-12-14";

describe("utcDay", () => {
  it("formats the UTC date", () => {
    expect(utcDay(Date.UTC(2026, 11, 14, 23, 59, 59))).toBe(DAY);
    expect(utcDay(Date.UTC(2026, 11, 15, 0, 0, 0))).toBe("2026-12-15");
  });
});

describe("chargeQuota", () => {
  it("uses the free-tier caps", () => {
    expect(DAILY_CAPS).toEqual({ rows: 10_000, requests: 10_000 });
  });
  it("charges rows per write and refuses past the cap without charging", () => {
    const s = fakeStorage();
    const caps = { rows: 10, requests: 100 };
    expect(chargeQuota(s, "d1", 6, DAY, caps)).toBe(true);
    expect(chargeQuota(s, "d1", 5, DAY, caps)).toBe(false);
    expect(chargeQuota(s, "d1", 4, DAY, caps)).toBe(true);
    expect(chargeQuota(s, "d1", 1, DAY, caps)).toBe(false);
    expect(chargeQuota(s, "d1", 0, DAY, caps)).toBe(true);
    // Backends are counted separately.
    expect(chargeQuota(s, "do", 10, DAY, caps)).toBe(true);
    // A new day starts from zero and drops the old rows.
    expect(chargeQuota(s, "d1", 10, "2026-12-15", caps)).toBe(true);
    expect(s.sql.exec("SELECT COUNT(*) AS n FROM quota WHERE day = ?", DAY).toArray()[0]?.n).toBe(0);
  });
  it("refuses once the request cap is reached", () => {
    const s = fakeStorage();
    const caps = { rows: 100, requests: 2 };
    expect(chargeQuota(s, "do", 0, DAY, caps)).toBe(true);
    expect(chargeQuota(s, "do", 0, DAY, caps)).toBe(true);
    expect(chargeQuota(s, "do", 0, DAY, caps)).toBe(false);
  });
  it("refuses with the default caps at 10,000 rows", () => {
    const s = fakeStorage();
    expect(chargeQuota(s, "d1", 10_000, DAY)).toBe(true);
    expect(chargeQuota(s, "d1", 1, DAY)).toBe(false);
  });
  it("throws on bad input and storage errors", () => {
    expect(() => chargeQuota(fakeStorage(), "d1", -1, DAY)).toThrow(RangeError);
    expect(() => chargeQuota(fakeStorage(), "d1", 1.5, DAY)).toThrow(RangeError);
    const broken: SqlTxnStorage = {
      transactionSync: () => {
        throw new Error("storage down");
      },
      sql: { exec: () => ({ toArray: () => [] }) },
    };
    expect(() => chargeQuota(broken, "d1", 1, DAY)).toThrow("storage down");
  });
});
