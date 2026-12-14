import { type JSX, splitProps } from "solid-js";

export type ButtonVariant = "primary" | "secondary" | "ghost";

export interface ButtonProps extends JSX.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: "sm" | "md";
}

/** A button. Defaults to `type="button"` so it never submits a form by accident. */
export function Button(props: ButtonProps): JSX.Element {
  const [local, rest] = splitProps(props, ["variant", "size", "class", "type"]);
  return (
    <button
      type={local.type ?? "button"}
      class={`btn btn-${local.variant ?? "secondary"} btn-${local.size ?? "md"} ${local.class ?? ""}`}
      {...rest}
    />
  );
}
