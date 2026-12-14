/** Durable Object that rate-limits one bearer token (keyed by its digest). */
import { DurableObject } from "cloudflare:workers";
import { take, type Bucket } from "./bucket";

export class RateLimiter extends DurableObject {
  private bucket: Bucket | undefined;

  /**
   * RPC: take one token at `rate` per second. State is kept in memory; if
   * the object is evicted the bucket restarts full, which allows at most
   * one extra burst of `rate`.
   */
  take(rate: number): boolean {
    const r = take(this.bucket, Date.now(), rate);
    this.bucket = r.next;
    return r.ok;
  }
}
