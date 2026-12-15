import { describe, expect, it } from "vitest";
import { ddlFor, ddlForAll, initDdl, isIndexed, parseAllowlist, SENTINEL_TABLE, tableAllowed } from "./tables";

describe("allowlist", () => {
  it("parses names, drops invalid ones and always allows the sentinel", () => {
    const a = parseAllowlist(" anomaly_t0 ,anomaly_x_ix,,Bad,anomaly_;drop");
    expect([...a].sort()).toEqual(["anomaly_sentinel", "anomaly_t0", "anomaly_x_ix"]);
    expect(parseAllowlist(undefined)).toEqual(new Set([SENTINEL_TABLE]));
  });
  it("requires both the pattern and the allowlist", () => {
    const a = new Set(["anomaly_t0", "notanomaly"]);
    expect(tableAllowed("anomaly_t0", a)).toBe(true);
    expect(tableAllowed("anomaly_t1", a)).toBe(false);
    expect(tableAllowed("notanomaly", a)).toBe(false);
    expect(tableAllowed(`anomaly_${"a".repeat(41)}`, new Set([`anomaly_${"a".repeat(41)}`]))).toBe(false);
  });
});

describe("ddl", () => {
  it("creates the SPEC schema, with an attr index only for _ix tables", () => {
    expect(isIndexed("anomaly_t0_ix")).toBe(true);
    expect(ddlFor("anomaly_t0")).toHaveLength(1);
    const ix = ddlFor("anomaly_t0_ix");
    expect(ix).toHaveLength(2);
    expect(ix[0]?.sql).toContain("id INTEGER PRIMARY KEY, trace TEXT NOT NULL");
    expect(ix[0]?.sql).toContain("w BIGINT NOT NULL");
    expect(ix[1]?.sql).toBe("CREATE INDEX IF NOT EXISTS anomaly_t0_ix_attr ON anomaly_t0_ix (attr)");
  });
  it("deduplicates tables and never creates the sentinel lazily", () => {
    expect(ddlForAll(["anomaly_a", "anomaly_a", "anomaly_b_ix", SENTINEL_TABLE])).toHaveLength(3);
    expect(initDdl(["anomaly_a", SENTINEL_TABLE])).toHaveLength(2);
  });
});
