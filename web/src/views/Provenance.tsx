import type { JSX } from "solid-js";
import type { Meta } from "../data/schemas";

/** Where a number came from: the generating command and run time. */
export function Provenance(props: { meta: Meta }): JSX.Element {
  return (
    <p class="provenance">
      Source: <code>{props.meta.generated_by}</code>, {props.meta.generated_at}
    </p>
  );
}
