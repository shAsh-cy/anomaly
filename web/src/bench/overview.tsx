/**
 * Benchmark page for the timeline panel (overview strip and detailed
 * timeline) on histories too large for the in-browser checker's size cap.
 * Built only when ANOMALY_BENCH_PAGES=1 (`make bench-ui`); the production
 * build does not contain it. The page fetches the history named in the URL
 * hash, which the benchmark serves, and mounts the app's components with
 * no anomaly selected.
 */
import { createResource, type JSX, Show } from "solid-js";
import { render } from "solid-js/web";
import { HistoryTimeline } from "../explorer/HistoryTimeline";
import { applyTheme } from "../app/theme";
import "../styles/tokens.css";
import "../styles/base.css";
import "../styles/components.css";
import "../styles/views.css";

function Bench(): JSX.Element {
  const [blob] = createResource(async () => (await fetch(location.hash.slice(1))).blob());
  return (
    <main class="app-main">
      <div class="viewer-timeline bench-panel">
        <Show when={blob()} fallback={<p>Fetching the history</p>}>
          {(b) => <HistoryTimeline source={b()} txns={[]} ops={new Map()} edge={undefined} />}
        </Show>
      </div>
    </main>
  );
}

applyTheme();
const root = document.getElementById("root");
if (root !== null) render(() => <Bench />, root);
