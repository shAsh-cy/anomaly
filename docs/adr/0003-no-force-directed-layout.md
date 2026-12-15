# 0003 No force-directed graph layout

Status: accepted (planning decision)

## Decision

No graph library is used. Witness cycles are short (at most 6 transactions in the committed evidence, 2026-12-15; no code enforces a limit) and are drawn with a deterministic ring layout. The operation timeline is a canvas renderer.

## Reasons

A force layout is non-deterministic, moves under the reader's eyes, and adds a large dependency for graphs this small. A ring keeps the cycle order readable as a cycle.
