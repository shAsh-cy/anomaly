/** Bindings from `wrangler.toml` and `.dev.vars`, and their wiring to the handler. */
import { runD1 } from "./d1";
import type { Deps } from "./handler";
import type { RateLimiter } from "./limiter-do";
import { parseRate } from "./limits";
import type { TxnStore } from "./store-do";
import { parseAllowlist } from "./tables";

/** Bindings and variables from `wrangler.toml` and `.dev.vars`. */
export interface Env {
  DB: D1Database;
  STORE: DurableObjectNamespace<TxnStore>;
  LIMITER: DurableObjectNamespace<RateLimiter>;
  WORKER_SECRET?: string;
  TABLE_ALLOWLIST?: string;
  RATE_LIMIT_PER_SEC?: string;
}

/** Name of the single Durable Object instance that stores the `do` tables. */
export const STORE_NAME = "anomaly-store";

/** Wire the handler's dependencies to real bindings. */
export function depsFromEnv(env: Env): Deps {
  const rate = parseRate(env.RATE_LIMIT_PER_SEC);
  return {
    secret: env.WORKER_SECRET,
    allow: parseAllowlist(env.TABLE_ALLOWLIST),
    limit: async (key) => env.LIMITER.get(env.LIMITER.idFromName(key)).take(rate),
    run: async (backend, plan, bookmark) => {
      if (backend === "d1") return runD1(env.DB, plan.stmts, bookmark, plan.requireSentinel);
      return env.STORE.get(env.STORE.idFromName(STORE_NAME)).run(plan.stmts, plan.requireSentinel);
    },
  };
}
