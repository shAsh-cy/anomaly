/**
 * Timeline worker logic, independent of the worker global so it can be
 * tested: load a history into columns, answer grid and window requests,
 * and hand typed arrays back with a transfer list.
 */
import { aggregate, type Grid, openTxns, overlapping, pick } from "./aggregate";
import { type Columns, parseColumns } from "./columns";
import type { FromTimeline, ToTimeline } from "./protocol";
import { readChunked } from "../worker/read";

export type Post = (msg: FromTimeline, transfer: Transferable[]) => void;

function gridBuffers(g: Grid | null): Transferable[] {
  return g === null ? [] : [g.cells.buffer];
}

export class TimelineEngine {
  private columns: Columns | null = null;
  private open: Uint32Array = new Uint32Array(0);
  private loaded = 0;

  constructor(
    private readonly post: Post,
    private readonly now: () => number = () => performance.now(),
  ) {}

  async handle(msg: ToTimeline): Promise<void> {
    switch (msg.type) {
      case "load":
        await this.load(msg.id, msg.source);
        return;
      case "grid": {
        const c = this.current(msg.id, msg.load);
        if (c === null) return;
        const t = this.now();
        const grid = aggregate(c, msg.req);
        this.post({ type: "grid", id: msg.id, grid, ms: this.now() - t }, gridBuffers(grid));
        return;
      }
      case "window": {
        const c = this.current(msg.id, msg.load);
        if (c === null) return;
        const t = this.now();
        const { t0, t1, maxBars, grid: shape } = msg.req;
        const idx = overlapping(c.txns, this.open, t0, t1, maxBars);
        const txns = idx === null ? null : pick(c.txns, idx, c.sessionIds, c.processIds);
        const grid = idx === null ? aggregate(c, { ...shape, t0, t1 }) : null;
        const transfer: Transferable[] =
          txns === null
            ? gridBuffers(grid)
            : [txns.start.buffer, txns.end.buffer, txns.session.buffer, txns.process.buffer, txns.outcome.buffer, txns.invoke.buffer];
        this.post({ type: "window", id: msg.id, window: { t0, t1, txns, grid, ms: this.now() - t } }, transfer);
        return;
      }
    }
  }

  private current(id: number, load: number): Columns | null {
    if (this.columns === null || load !== this.loaded) {
      this.post({ type: "stale", id }, []);
      return null;
    }
    return this.columns;
  }

  private async load(id: number, source: Blob | string): Promise<void> {
    const t = this.now();
    this.columns = null;
    this.loaded = id;
    let text: string;
    try {
      text = typeof source === "string" ? source : await readChunked(source, () => undefined);
    } catch {
      this.post({ type: "load-failed", id, reason: "unreadable" }, []);
      return;
    }
    const parsed = parseColumns(text);
    if (!parsed.ok) {
      this.post({ type: "load-failed", id, reason: parsed.reason }, []);
      return;
    }
    const c = parsed.columns;
    this.columns = c;
    this.open = openTxns(c.txns);
    const meta = {
      ops: c.n,
      sessionIds: c.sessionIds.slice(),
      processIds: c.processIds.slice(),
      t0: c.t0,
      t1: c.t1,
      kinds: c.kinds,
      txns: c.txns.n,
      skipped: c.skipped,
      loadMs: this.now() - t,
    };
    this.post({ type: "loaded", id, meta }, [meta.sessionIds.buffer, meta.processIds.buffer]);
  }
}
