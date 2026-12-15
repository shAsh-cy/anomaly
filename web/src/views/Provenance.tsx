import { For, type JSX } from "solid-js";
import type { Meta } from "../data/schemas";

/** Split a command list at "; " outside parentheses. */
export function splitCommands(text: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === "(") depth++;
    else if (ch === ")") depth = Math.max(0, depth - 1);
    else if (ch === ";" && depth === 0 && text[i + 1] === " ") {
      out.push(text.slice(start, i));
      start = i + 2;
    }
  }
  out.push(text.slice(start));
  return out.filter((c) => c.trim() !== "");
}

/**
 * Where a number came from: the generating commands and run time. A
 * command list joined with "; " is shown one command per line.
 */
export function Provenance(props: { meta: Meta }): JSX.Element {
  const commands = (): string[] => splitCommands(props.meta.generated_by);
  return (
    <div class="provenance">
      <p>
        Generated {props.meta.generated_at} by {commands().length === 1 ? "this command" : "these commands"}:
      </p>
      <ul class="provenance-commands">
        <For each={commands()}>
          {(c) => (
            <li>
              <code>{c}</code>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}
