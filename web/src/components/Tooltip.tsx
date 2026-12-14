import { createUniqueId, type JSX } from "solid-js";

export interface TooltipProps {
  /** Tooltip text; also exposed through aria-describedby. */
  text: string;
  children: JSX.Element;
}

/**
 * Shows `text` on hover and keyboard focus of the wrapped element. The
 * wrapper is focusable only through its child; CSS reveals the bubble.
 */
export function Tooltip(props: TooltipProps): JSX.Element {
  const id = createUniqueId();
  return (
    <span class="tooltip" aria-describedby={`tip-${id}`}>
      {props.children}
      <span role="tooltip" id={`tip-${id}`} class="tooltip-bubble">
        {props.text}
      </span>
    </span>
  );
}
