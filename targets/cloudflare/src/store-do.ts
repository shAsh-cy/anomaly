/** Durable Object with SQLite storage that holds the `do` backend's tables. */
import { DurableObject } from "cloudflare:workers";
import { runSql } from "./store";
import type { ExecResult, Stmt } from "./types";

export class TxnStore extends DurableObject {
  /** RPC: run a planned transaction. Callers are only this Worker. */
  run(stmts: Stmt[], requireSentinel: boolean): ExecResult {
    return runSql(this.ctx.storage, stmts, requireSentinel);
  }
}
