/**
 * Start-up and check times of the in-browser checker, as the worker
 * measured them. The data attributes carry the raw numbers for the
 * browser performance run (`e2e/perf.bench.ts`).
 */
import { type JSX, Show } from "solid-js";
import type { Report } from "../gen/types";
import type { ClientEvent } from "../worker/client";
import type { CheckTiming } from "../worker/protocol";

type Ready = Extract<ClientEvent, { type: "ready" }>;

export function ms(v: number): string {
  return v < 10 ? v.toFixed(1) : Math.round(v).toLocaleString("en-US");
}

export function CheckerStatus(props: { ready: Ready | null }): JSX.Element {
  return (
    <p
      class="own-checker small muted"
      role="status"
      data-ready={props.ready === null ? "false" : "true"}
      data-startup-ms={props.ready?.startup.totalMs}
      data-compile-ms={props.ready?.startup.compileMs}
      data-instantiate-ms={props.ready?.startup.instantiateMs}
      data-spawn-ms={props.ready?.spawnMs}
      data-compiled={props.ready === null ? undefined : String(props.ready.startup.compiled)}
    >
      <Show when={props.ready} fallback="Starting the checker">
        {(r) =>
          r().startup.compiled
            ? `Checker ready: compiled and started in ${ms(r().startup.totalMs)} ms`
            : `Checker ready: restarted in ${ms(r().startup.totalMs)} ms`
        }
      </Show>
    </p>
  );
}

export function TimingLine(props: { timing: CheckTiming; report: Report }): JSX.Element {
  const inconsistent = (): number => props.report.models.filter((m) => m.verdict === "inconsistent").length;
  return (
    <p
      class="own-timing small muted"
      data-check-ms={props.timing.checkMs}
      data-check-number={props.timing.checkNumber}
      data-inconsistent={inconsistent()}
    >
      Checked in {ms(props.timing.checkMs)} ms in this tab
      {props.timing.checkNumber === 1 ? " (first check since the checker started)" : ""}.
    </p>
  );
}
