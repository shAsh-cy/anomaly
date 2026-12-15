import { render } from "solid-js/web";
import { App } from "./App";
import { applyTheme } from "./app/theme";
import { startCheckerWhenIdle } from "./worker/client";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/components.css";
import "./styles/views.css";

applyTheme();
const root = document.getElementById("root");
if (root !== null) render(() => <App />, root);
// Compile the WASM checker once, off the critical path of the first render.
startCheckerWhenIdle();
