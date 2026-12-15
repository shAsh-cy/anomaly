# 0030 Whole-history overview strip and windowed timeline

Status: accepted (Fix 1, workstream X4)

## Context

The timeline drew only the witness cycle's transactions, so it could not
show a 20,000-operation history (target: 60 frames per second at 20,000
operations; usable at 1,000,000).

## Decision

- A second worker, the timeline worker (`web/src/overview/`), reads the
  history (text or file) into typed-array columns: per operation its time,
  session rank, process rank and type; per transaction its invoke and
  completion, paired per process as the history format defines, sorted by
  invoke time. It reads fields only; inference stays in `anomaly-core`
  (R1). It is separate from the checker worker so that cancelling a check,
  which terminates the checker worker, keeps the index, and so that the
  explorer's scenarios, which need no check, can use it.
- The overview strip asks for a grid of lanes by pixel columns, each cell
  holding the counts of operations, ok, fail and info. The worker
  aggregates and transfers the cells (`postMessage` with a transfer list).
  The strip asks again only when it is resized. One lane per session; when
  sessions outnumber the lanes that fit (3 px each), consecutive sessions
  share a row and the gutter shows the session and row counts.
- Drawing: bar height is the count (square-root scale); failed and unknown
  outcomes are ticks on the top and bottom edge of the lane, so position as
  well as colour tells them apart; one path per colour. Anomaly
  transactions are triangles in a marker row, labelled "anomaly", and are
  listed for screen readers.
- The brush is a DOM element over the canvas, so brushing redraws nothing
  on the strip. Pointer moves are coalesced to one window update per
  animation frame. Keyboard: arrow keys move the window by a tenth of its
  width, Shift with an arrow key moves its right edge, Page Up and Page
  Down move by a whole width, Home and End jump to the ends. It is a
  slider with an accessible name and value text.
- The detailed timeline draws the transactions overlapping the brushed
  window, which the worker selects. Above 1,500 transactions it receives
  the window aggregated per column (lanes by process or session) and says
  so; the anomaly's transactions stay marked. Window requests are coalesced:
  one in flight, and only the newest waiting request is sent next.
- The default window is the selected anomaly's transactions with half
  their span on each side, or the whole history when there is none.
- The 1,000,000-operation measurement uses a benchmark page
  (`web/bench/overview.html`, built only with `ANOMALY_BENCH_PAGES=1`)
  that mounts the same components without the checker, because such a
  history exceeds the in-browser checker's 50 MB cap.

## Consequences

The main thread does no per-operation work and creates no per-operation
DOM; its per-update work is bounded by the window cap and the grid size.
The history is held twice while a file is checked (checker worker and
timeline worker). The overview reads Anomaly JSONL only; for Elle inputs it
says so.
