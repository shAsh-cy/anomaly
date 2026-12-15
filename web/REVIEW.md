# UI review log

Screenshots are written by `e2e/screenshots.spec.ts` (fixtures) and
`e2e/screenshots-real.spec.ts` (the generated data in `public/data/`) to
`e2e/screenshots/<width>-<theme>/` (git-ignored). Real-data files are
prefixed `real-`. Run them with
`scripts/pw-env.sh npx --no-install playwright test screenshots`.

## Round 1 (2026-12-15): real data, first look

Added `e2e/screenshots-real.spec.ts`: every curated scenario, the last
narration step, the ribbon, matrix, evidence, check your own with a real
anomaly history (lost update, PostgreSQL phantom) and with an Elle file, and
keyboard focus on the tab list, in both themes at 390, 1366 and 1440 px.
Every shot also asserts that the page does not scroll sideways.

Issues found (17):

1. Scenario descriptions were clamped to two lines, cutting the
   explanation mid-sentence on every real scenario
   (`real-explorer-pg-rr-phantom-write-skew`, `real-explorer-long-fork`).
2. A scenario with no anomalies pushed its empty state to the bottom of a
   tall blank panel, and said nothing about what the checker did conclude
   (`real-explorer-pg-rr-item-projection`).
3. Non-cycle anomalies (G1a) showed the same detail sentence twice, in an
   empty ring panel and an empty narration panel, and never showed the
   transactions involved (`real-explorer-aborted-read`).
4. Matrix: "not detected" was red and "detected" green. For a target
   matrix neither is a verdict (read uncommitted is allowed to show G1a);
   160 red cells read as 160 failures (`real-matrix`).
5. Matrix: anomaly class names wrapped mid-word, the class column scrolled
   away with the 15 target columns, and the page kept a 1200 px cap.
6. Provenance lines (up to 9 chained commands) wrapped at hyphens inside
   flags (`--\nprocesses`), unreadable.
7. Evidence: the 54 enumeration bounds were one run-on paragraph.
8. Evidence: Elle card with no rows showed table headers and nothing else.
9. Evidence: bench was a 10-group bar list in a one-third column, names
   such as "floor (parse and intern)" wrapped in an 88 px slot, and small
   values had invisible bars on a shared scale.
10. Evidence: planted-bug detection rates (for example B7 1/40) lived only
    in a hover title, so "detected" hid a 2.5% rate.
11. Evidence: cards in a row stretched to the tallest, leaving large blank
    areas.
12. Check your own: "1 anomalies found".
13. Check your own: the verdict table came after the whole viewer and
    stretched its three columns over the full width.
14. 390 px: the verdict table overflowed the page sideways
    (`390-*/real-check-anomaly`, page 453 px wide).
15. 390 px: the ribbon page overflowed to 680 px: visually hidden cells
    (absolutely positioned) escaped the scroll container.
16. 390 px: the "Check your own" tab was hidden off the tab strip with no
    scroll cue.
17. 390 px: the scenario picker sat below the whole viewer, so switching
    scenario meant scrolling past everything.

Also: the ribbon's Observed row was blank when the proof records no
observed version (the read did not return the row).

Fixes:

- Full scenario description (1); stage aligned to the top and the report's
  verdict per model shown for scenarios with no anomalies (2); non-cycle
  anomalies show transaction cards with operations and outcome, the detail
  once under "Why this is an anomaly", and no edge legend (3).
- Matrix: neutral "not detected", accent-marked "detected", italic "not
  run"; a sentence saying what detected means; sticky, unwrapped class
  column; full-width page (4, 5).
- Provenance lists one command per line, split at "; " outside
  parentheses (6).
- Bounds grouped by preset in a collapsed details element (7); Elle card
  says "Not run" with the reason from the file's command (8); bench as a
  workload by checker table with ops/s and seconds, full width, "no time
  recorded" for null times (9); planted table full width with the
  description column (10); cards align to the top (11).
- Plural fixed (12); verdicts moved above the viewer, auto width, in a
  scroll container (13, 14); scroll containers are positioned (15); tabs
  wrap on narrow screens (16); picker comes first on narrow screens as a
  horizontal row of titles (17).
- Ribbon Observed row reads "no version: the read did not observe this
  row" when the proof has none.

Data notes (not edited; reported):

- `bench.json` has Elle rows with `seconds: null` although elle-cli was
  not installed (`elle.json` says so); the format cannot tell "not run"
  from "did not finish". The UI now says "no time recorded".
- `planted.json` marks B7 "detected" at 1 of 40 runs; the status alone
  overstates it, so the description (with the rate) is now shown.
- Scenario and planted text uses "first-committer-wins", a technical term
  that contains the word R8 lists.

## Round 2 (2026-12-15): after the round 1 fixes

Rebased onto main (public-text review: "Throughput per checker", "no time
recorded"). Issues found (8):

1. Showing the whole scenario description squeezed the ring at 1366 x 768:
   card text dropped to about 7 px (`1366-*/real-explorer-pg-rr-phantom-write-skew`).
2. Bench table: columns spread over 1200 px and the workload names sat on
   a different baseline from the two-line cells (`real-evidence`).
3. Narrow picker: the current scenario could sit off-screen in the
   horizontal row (`390-light/real-explorer-lost-update`).
4. Focus ring on the view tabs was clipped by the scrolling tab strip, so
   only one edge showed (`1440-light/real-focus-tab`); same for the narrow
   picker row.
5. Ribbon at 390 px: the "no version" note was centred across six columns
   and started off-screen (`390-light/real-ribbon`).
6. Verdict table at 390 px hid the Anomalies column behind a sideways
   scroll (`390-*/real-check-pg-phantom`).
7. R8: narration said "T2 first (process order)" and the legend tooltips
   said "the first transaction".
8. `e2e/explorer.spec.ts` asserted the old narrow order (ring before
   picker); updated to the new one (a picker row under 160 px, then the
   ring in the top half of the screen).

Fixes: descriptions over 160 characters start clamped to two lines with a
"Show the full description" toggle (1); bench table auto width with top
alignment (2); the current picker item scrolls into view (3); inset focus
outlines inside scrolling strips (4); left-aligned note (5); model names
wrap at hyphens under 480 px (6); "T2 before T5 (process order)" and
source/target wording in the legend (7).

## Round 3 (2026-12-15): check of round 2

Full suite green (168 Playwright tests, 114 unit tests). Every real-data
shot passes the no-sideways-scroll check at 390, 1366 and 1440 px in both
themes. Initial JavaScript: 23.8 KiB gzip (index chunk), under the 90 KB
budget of ADR 0002. Nothing found above cosmetic.

Remaining (cosmetic or out of scope):

- At 390 px, a 3-transaction ring puts the two lower cards about 30 px
  apart, so an order edge between them is mostly hidden and its label
  sits on the card borders (`390-*/real-explorer-stale-session-read`).
  The fix belongs in the ring layout (`explorer/ring.ts`, ADR 0003).
- At 390 px, ring card text renders at about 9.5 px because the 360-wide
  drawing is scaled down to the card width.
- The ribbon's "no version" note spans all version columns and needs a
  sideways scroll to read in full on phones.
- Soundness and Completeness cards repeat the same five-command
  provenance because both read `enumeration.json`.
- The matrix needs a sideways scroll at every width (15 targets); the
  class column stays fixed, but there is no visual cue that more columns
  follow.
