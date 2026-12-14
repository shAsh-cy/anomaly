import { fireEvent, render, screen } from "@solidjs/testing-library";
import { createSignal } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Button, Card, Chip, EmptyState, Tabs, ToastRegion, Tooltip, toast } from ".";
import { currentToasts, dismiss } from "./Toast";

afterEach(() => {
  vi.useRealTimers();
});

describe("components", () => {
  it("button defaults to type button with variant classes", () => {
    const onClick = vi.fn();
    render(() => (
      <Button variant="primary" size="sm" onClick={onClick}>
        Go
      </Button>
    ));
    const b = screen.getByText("Go");
    expect(b.getAttribute("type")).toBe("button");
    expect(b.className).toContain("btn-primary btn-sm");
    fireEvent.click(b);
    expect(onClick).toHaveBeenCalled();
  });

  it("card renders heading levels and actions", () => {
    render(() => (
      <>
        <Card heading="Two" actions={<span>act</span>}>
          body
        </Card>
        <Card heading="Three" level={3} />
        <Card>plain</Card>
      </>
    ));
    expect(screen.getByRole("heading", { level: 2, name: "Two" })).toBeTruthy();
    expect(screen.getByRole("heading", { level: 3, name: "Three" })).toBeTruthy();
    expect(screen.getByText("act")).toBeTruthy();
  });

  it("chip is a label or a toggle", () => {
    const onClick = vi.fn();
    render(() => (
      <>
        <Chip tone="good">ok</Chip>
        <Chip pressed onClick={onClick}>
          toggle
        </Chip>
      </>
    ));
    expect(screen.getByText("ok").tagName).toBe("SPAN");
    const t = screen.getByText("toggle");
    expect(t.getAttribute("aria-pressed")).toBe("true");
    fireEvent.click(t);
    expect(onClick).toHaveBeenCalled();
  });

  it("tabs support arrow, Home and End keys", () => {
    const [sel, setSel] = createSignal<"a" | "b" | "c">("a");
    render(() => (
      <Tabs
        items={[
          { id: "a", label: "A" },
          { id: "b", label: "B" },
          { id: "c", label: "C" },
        ]}
        selected={sel()}
        onSelect={setSel}
        label="Views"
        idPrefix="t"
      />
    ));
    const a = screen.getByRole("tab", { name: "A" });
    expect(a.getAttribute("tabindex")).toBe("0");
    fireEvent.keyDown(a, { key: "ArrowLeft" });
    expect(sel()).toBe("c");
    fireEvent.keyDown(a, { key: "Home" });
    expect(sel()).toBe("a");
    fireEvent.keyDown(a, { key: "ArrowRight" });
    expect(sel()).toBe("b");
    fireEvent.keyDown(a, { key: "End" });
    expect(sel()).toBe("c");
    fireEvent.keyDown(a, { key: "q" });
    fireEvent.click(screen.getByRole("tab", { name: "B" }));
    expect(sel()).toBe("b");
  });

  it("tooltip is linked by aria-describedby", () => {
    render(() => (
      <Tooltip text="help">
        <button type="button">x</button>
      </Tooltip>
    ));
    const tip = screen.getByRole("tooltip");
    expect(tip.textContent).toBe("help");
    expect(tip.parentElement?.getAttribute("aria-describedby")).toBe(tip.id);
  });

  it("toasts appear, can be dismissed and expire", () => {
    vi.useFakeTimers();
    render(() => <ToastRegion />);
    toast("saved");
    const id = toast("failed", "bad", 100);
    expect(screen.getByText("saved")).toBeTruthy();
    fireEvent.click(screen.getAllByLabelText("Dismiss message")[0] as HTMLElement);
    expect(currentToasts().map((t) => t.text)).toEqual(["failed"]);
    vi.advanceTimersByTime(150);
    expect(currentToasts()).toEqual([]);
    dismiss(id);
  });

  it("empty state carries tone, role and action", () => {
    render(() => (
      <EmptyState title="Broken" tone="bad" role="alert" action={<button type="button">Retry</button>}>
        <p>detail</p>
      </EmptyState>
    ));
    const el = screen.getByRole("alert");
    expect(el.className).toContain("empty-bad");
    expect(screen.getByText("Retry")).toBeTruthy();
  });
});
