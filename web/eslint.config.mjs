// Web lint config: the workspace rules plus an ignore for the generated
// wasm-bindgen output in src/wasm/ (git-ignored, built by build-wasm.sh).
import root from "../eslint.config.mjs";

export default [{ ignores: ["src/wasm/**", "e2e/screenshots/**"] }, ...root];
