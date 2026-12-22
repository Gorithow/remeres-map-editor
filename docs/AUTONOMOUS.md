# Autonomous rewrite protocol

Filip's instruction (2026-12-17): rewrite RME to full parity in one
continuous effort, over days if needed, **without asking him for input**.
He will ping "keep rewriting and verifying" to continue; scheduled runs do
the same between pings. Do not ask him to choose scope, order or design —
decide, document the decision here or in ROADMAP.md, and move on.

## Each work session

1. Read `docs/PARITY.md` (module inventory + status), `docs/ROADMAP.md`
   and the tail of `docs/WORKLOG.md` to see where the last session stopped.
2. Pick the next chunk by dependency order, roughly:
   appearances/sprites + renderer → ground brush + autoborders →
   wall/carpet/table/doodad brushes → palettes/dialogs/properties →
   minimap → creature/NPC/monster databases → OTMM/OTGZ →
   Lua API → live collaboration → Cyclopedia export → updater/importers.
   Within a chunk, prefer behaviour that can be verified headlessly.
3. Port behaviour from the C++ original at
   `~/workspace/projects/remeres-map-editor` (re-clone if missing).
   Match file formats exactly; preserve unknown data verbatim.
4. Verify before claiming progress:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - real-data checks where applicable: `rme-cli semantic-verify` and
     `verify` on Canary's `canary.otbm` (sparse-clone
     `opentibiabr/canary`, `data-canary/world`), `data-inspect` on the
     original `data/` files.
5. Update `scripts/parity_inventory.py` statuses, regenerate
   `docs/PARITY.md`, tick `docs/ROADMAP.md`, append a dated entry to
   `docs/WORKLOG.md` (what was done, verification results, next chunk).
6. `git add -A` in the repo (no commit identity configured; do not invent
   one) and refresh `~/workspace/projects/remeres-map-editor-rust.tar.gz`
   excluding `target/` and `.git/`.

## Reporting

Do not bother Filip with routine progress. Report only:
- a finished roadmap stage or a parity milestone worth seeing,
- a genuine blocker that cannot be worked around,
- full parity reached (then disable the schedule).

Everything else goes to `docs/WORKLOG.md` only.
