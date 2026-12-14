# 0003 No force-directed graph layout

Status: accepted (planning decision)

## Decision

No graph library is used. Witness cycles are 2 to 8 transactions and are drawn with a deterministic ring layout. The operation timeline is a canvas renderer.

## Reasons

A force layout is non-deterministic, moves under the reader's eyes, and adds a large dependency for graphs that never exceed eight nodes. A ring keeps the cycle order readable as a cycle.
