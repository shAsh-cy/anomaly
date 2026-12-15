/**
 * Narration: one plain-English step per witness edge, rendered from the
 * structured proof (`Justification`) produced by the checker. This is
 * formatting only (rule R1): every fact comes from the proof's fields; the
 * text never infers anything the proof does not state.
 */
import type { Justification, Pred, VersionInfo, WitnessEdge } from "../gen/types";

export interface NarrationContext {
  /** Table names from the history header, indexed by `tbl`. */
  tables: readonly string[];
}

export interface NarrationStep {
  /** Index of the edge in the anomaly. */
  index: number;
  /** For example "T4 rw T9". */
  title: string;
  /** For example "predicate, rule H4-hi". */
  basis: string;
  sentences: string[];
}

export const txnName = (n: number): string => `T${n}`;

export function tableName(tbl: number | null, ctx: NarrationContext): string {
  if (tbl === null) return "the table";
  return ctx.tables[tbl] ?? `table ${tbl}`;
}

export function predText(pred: Pred | null): string {
  if (pred === null) return "a predicate";
  const { lo, hi, grp } = pred;
  let base: string;
  if (lo !== undefined && hi !== undefined) base = `attr between ${lo} and ${hi}`;
  else if (lo !== undefined) base = `attr >= ${lo}`;
  else if (hi !== undefined) base = `attr <= ${hi}`;
  else base = "any attr";
  return grp === undefined ? base : `${base} and grp = ${grp}`;
}

export function versionName(v: VersionInfo | undefined): string {
  if (v === undefined) return "an unknown version";
  if (v.token === null) return "absent";
  return v.tombstone ? `tombstone ${v.token}` : String(v.token);
}

export function bracket(names: readonly string[]): string {
  return `[${names.join(", ")}]`;
}

export function orList(names: readonly string[]): string {
  if (names.length <= 1) return names[0] ?? "nothing";
  return `${names.slice(0, -1).join(", ")} or ${names[names.length - 1] ?? ""}`;
}

function rowText(p: Justification): string {
  return p.row === null ? "the row" : `row ${p.row}`;
}

function candidateNames(p: Justification): string[] {
  if (p.candidates === null) return [];
  const [lo, hi] = p.candidates;
  return p.versions.slice(lo, hi + 1).map(versionName);
}

function observedText(p: Justification): string {
  return p.observed === null ? "" : ` (version ${versionName(p.versions[p.observed])})`;
}

function predicateRead(reader: string, p: Justification, ctx: NarrationContext): string {
  return `${reader} read rows of ${tableName(p.tbl, ctx)} with ${predText(p.pred)}`;
}

function narrateH4Hi(f: string, t: string, p: Justification, ctx: NarrationContext): string[] {
  const row = rowText(p);
  const cands = candidateNames(p);
  const succ = p.candidates === null ? undefined : p.versions[p.candidates[1] + 1];
  const succName = versionName(succ);
  const matchPart = succ?.sat === true ? ` and ${bracket([succName])} does` : "";
  return [
    `${predicateRead(f, p, ctx)} and did not return ${row}.`,
    `${capital(row)} versions ${bracket(cands)} do not match${matchPart}, so ${f} read ${orList(cands)} and precedes ${t}, which wrote ${succName}.`,
  ];
}

function narrateH4Lo(f: string, t: string, p: Justification, ctx: NarrationContext): string[] {
  const row = rowText(p);
  const cands = candidateNames(p);
  const lo = p.candidates === null ? undefined : p.versions[p.candidates[0]];
  return [
    `${predicateRead(t, p, ctx)} and did not return ${row}.`,
    `${capital(row)} versions ${bracket(cands)} do not match, so ${t} read ${orList(cands)}, no earlier than ${versionName(lo)}, which ${f} wrote. ${f} precedes ${t}.`,
  ];
}

function narrateData(edge: WitnessEdge, ctx: NarrationContext): string[] {
  const p = edge.proof;
  const f = txnName(edge.from);
  const t = txnName(edge.to);
  const row = rowText(p);
  const tbl = tableName(p.tbl, ctx);
  switch (p.rule) {
    case "item-ww":
      return [`${f} wrote ${row} of ${tbl}, and ${t} wrote a later version of it.`];
    case "item-wr":
      return [`${t} read ${row} of ${tbl} and saw the version ${f} wrote${observedText(p)}.`];
    case "item-rw":
      return [
        `${f} read ${row} of ${tbl}${observedText(p)}, and ${t} wrote a later version, so ${f} precedes ${t}.`,
      ];
    case "H1":
      return [`${predicateRead(t, p, ctx)} and returned ${row}${observedText(p)}, which ${f} wrote.`];
    case "H4-hi":
      return narrateH4Hi(f, t, p, ctx);
    case "H4-lo":
      return narrateH4Lo(f, t, p, ctx);
    case "H6":
      return edge.kind === "wr"
        ? [`${t} computed an aggregate over rows of ${tbl} with ${predText(p.pred)} that included ${row} as ${f} wrote it.`]
        : [`${f} computed an aggregate over rows of ${tbl} with ${predText(p.pred)} that did not include ${row}, and ${t} wrote a later version, so ${f} precedes ${t}.`];
    case "H7":
      return [`${t} upserted ${row} of ${tbl} on top of the version ${f} wrote${observedText(p)}.`];
    case "Realtime":
      return [`${f} completed before ${t} was invoked (real-time order).`];
    case "Process":
      return [`${f} and ${t} ran on the same process, ${f} before ${t} (process order).`];
    case "Session":
      return [`${f} and ${t} ran in the same session, ${f} before ${t} (session order).`];
  }
}

function capital(s: string): string {
  return s.length === 0 ? s : s.charAt(0).toUpperCase() + s.slice(1);
}

export function narrateEdge(edge: WitnessEdge, index: number, ctx: NarrationContext): NarrationStep {
  const basis = edge.source === "order" ? `order, rule ${edge.proof.rule}` : `${edge.source}, rule ${edge.proof.rule}`;
  return {
    index,
    title: `${txnName(edge.from)} ${edge.kind} ${txnName(edge.to)}`,
    basis,
    sentences: narrateData(edge, ctx),
  };
}

export function narrateEdges(edges: readonly WitnessEdge[], ctx: NarrationContext): NarrationStep[] {
  return edges.map((e, i) => narrateEdge(e, i, ctx));
}
