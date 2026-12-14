# 0002 The UI is SolidJS

Status: accepted (planning decision)

## Decision

The browser explorer uses SolidJS.

## Reasons

Signals with fine-grained updates, no hooks, no re-render cycles, and a small runtime, which helps the initial JavaScript budget (under 90 KB gzip).
