import { For, type JSX } from "solid-js";
import type { Report } from "../gen/types";
import { Chip } from "./Chip";

/** The checker's verdict per consistency model, as the report gives it. */
export function Verdicts(props: { report: Report }): JSX.Element {
  return (
    <div class="table-scroll">
      <table class="data-table verdicts">
        <caption class="sr-only">Verdict per consistency model</caption>
        <thead>
          <tr>
            <th scope="col">Model</th>
            <th scope="col">Verdict</th>
            <th scope="col">Anomalies</th>
          </tr>
        </thead>
        <tbody>
          <For each={props.report.models}>
            {(m) => (
              <tr>
                <th scope="row" class="mono">
                  {m.model}
                </th>
                <td>
                  <Chip tone={m.verdict === "consistent" ? "good" : m.verdict === "inconsistent" ? "bad" : "neutral"}>
                    {m.verdict}
                  </Chip>
                </td>
                <td class="tabular">{m.anomalies.length}</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
    </div>
  );
}
