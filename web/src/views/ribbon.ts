/**
 * Cells of the predicate ribbon: a row's versions in order with the marks
 * the proof carries (which match, the candidate interval, the observed
 * version, the bound the edge came from). Read straight from the
 * `Justification`; nothing is inferred.
 */
import type { Justification, WitnessEdge } from "../gen/types";
import { versionName } from "../explorer/narrate";

export type Match = "matches" | "does not match" | "unknown";

export interface RibbonCell {
  index: number;
  name: string;
  attr: number | null;
  match: Match;
  writer: number | null;
  candidate: boolean;
  observed: boolean;
  /** Set on the version the edge's bound points at. */
  bound: "H4-lo" | "H4-hi" | null;
}

export interface Ribbon {
  cells: RibbonCell[];
  candidates: [number, number] | null;
  boundIndex: number | null;
}

/** Index of the version an edge's bound refers to, if the rule has one. */
export function boundIndex(p: Justification): number | null {
  if (p.candidates === null) return null;
  if (p.rule === "H4-lo") return p.candidates[0];
  if (p.rule === "H4-hi") {
    const next = p.candidates[1] + 1;
    return next < p.versions.length ? next : null;
  }
  return null;
}

export function ribbon(p: Justification): Ribbon {
  const bound = boundIndex(p);
  const rule = p.rule === "H4-lo" || p.rule === "H4-hi" ? p.rule : null;
  const cells = p.versions.map((v, index): RibbonCell => {
    const inCandidates = p.candidates !== null && index >= p.candidates[0] && index <= p.candidates[1];
    return {
      index,
      name: versionName(v),
      attr: v.attr,
      match: v.sat === null ? "unknown" : v.sat ? "matches" : "does not match",
      writer: v.writer,
      candidate: inCandidates,
      observed: p.observed === index,
      bound: index === bound ? rule : null,
    };
  });
  return { cells, candidates: p.candidates, boundIndex: bound };
}

export const isPredicateEdge = (e: WitnessEdge): boolean => e.source === "predicate";
