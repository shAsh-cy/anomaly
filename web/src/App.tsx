/** App shell: header, view tabs, theme toggle and the current view. */
import { type JSX, lazy, Match, onCleanup, Suspense, Switch } from "solid-js";
import { createExplorerState } from "./app/scenarios";
import { listenToHash, navigate, view, VIEWS } from "./app/route";
import { theme, toggleTheme } from "./app/theme";
import { Button } from "./components/Button";
import { EmptyState } from "./components/EmptyState";
import { Tabs } from "./components/Tabs";
import { ToastRegion } from "./components/Toast";
import { Explorer } from "./explorer/Explorer";

const RibbonView = lazy(() => import("./views/Ribbon"));
const MatrixView = lazy(() => import("./views/Matrix"));
const EvidenceView = lazy(() => import("./views/Evidence"));
const CheckOwnView = lazy(() => import("./views/CheckOwn"));

export function App(): JSX.Element {
  const explorer = createExplorerState();
  onCleanup(listenToHash());
  return (
    <>
      <a class="skip-link" href="#view-panel">
        Skip to content
      </a>
      <header class="app-header">
        <div class="brand">
          <span class="brand-name">Anomaly</span>
          <span class="brand-sub">an anomaly microscope</span>
        </div>
        <Tabs items={VIEWS} selected={view()} onSelect={navigate} label="Views" idPrefix="view" />
        <Button
          variant="ghost"
          size="sm"
          class="theme-toggle"
          aria-label={`Switch to ${theme() === "dark" ? "light" : "dark"} theme`}
          onClick={toggleTheme}
        >
          {theme() === "dark" ? "Light theme" : "Dark theme"}
        </Button>
      </header>
      <main id="view-panel" class="app-main" role="tabpanel" aria-labelledby={`view-tab-${view()}`} tabIndex={-1}>
        <Suspense fallback={<EmptyState title="Loading view" />}>
          <Switch>
            <Match when={view() === "explorer"}>
              <Explorer
                state={explorer}
                onOpenRibbon={() => {
                  navigate("ribbon");
                }}
              />
            </Match>
            <Match when={view() === "ribbon"}>
              <RibbonView
                state={explorer}
                onBack={() => {
                  navigate("explorer");
                }}
              />
            </Match>
            <Match when={view() === "matrix"}>
              <MatrixView />
            </Match>
            <Match when={view() === "evidence"}>
              <EvidenceView />
            </Match>
            <Match when={view() === "check"}>
              <CheckOwnView />
            </Match>
          </Switch>
        </Suspense>
      </main>
      <ToastRegion />
    </>
  );
}
