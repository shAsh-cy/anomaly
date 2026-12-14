/** Durable Object holding the daily quotas; one instance for the whole Worker. */
import { DurableObject } from "cloudflare:workers";
import { chargeQuota, utcDay } from "./quota";
import type { Backend } from "./types";

export class QuotaKeeper extends DurableObject {
  /** RPC: charge one transaction writing `rows` rows; false when over a daily cap. */
  charge(backend: Backend, rows: number): boolean {
    return chargeQuota(this.ctx.storage, backend, rows, utcDay(Date.now()));
  }
}
