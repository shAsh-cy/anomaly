/** Worker entry point and Durable Object exports. Only handlers and classes are exported here. */
import { depsFromEnv, type Env } from "./env";
import { handle } from "./handler";

export { QuotaKeeper } from "./quota-do";
export { RateLimiter } from "./limiter-do";
export { TxnStore } from "./store-do";

export default {
  fetch: (req, env) => handle(req, depsFromEnv(env)),
} satisfies ExportedHandler<Env>;
