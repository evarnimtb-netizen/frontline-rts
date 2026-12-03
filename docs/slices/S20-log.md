# S20 log (split combat.rs and vehicle.rs; at most 150 lines)
Spec: `docs/slices/S20-file-split.md`. Branch `s20-build` (local, not pushed), base `<BASE>` = `6a331cb` (main with PR 13; SAVE 35,
PROTOCOL 18). Commits: `a126d79` plan, Build A `6d5d26b` (A1) to `14d4a20` (A11), Build B `673ccf4` (B1) to `bc5afc4` (B7). Merged with S19
on `claude/project-thread-crtlhw` (HEAD `8f462ba` before this docs commit). Commit only your files, never `git add -A`, never `target/`.

## For the next stage (rewritten by every stage; at most 30 lines)
**State: S20 Builds A and B done, reviewed (nothing behavioural), documented.** Build C (optional) was not built. Next: the owner's merge OK.
**Versions:** SAVE **35 -> 36 comes from S19, not from S20**; S20 changes no save, protocol, TOML or layout (a pure move).
**Proof:** `tools/split_check.py` 0 problems on both manifests; test-name list identical (1546 names); Kessel Ridge 40 set **same 40/40**
against main `6a331cb` and **every match hash equal** to main's; `tools/check.sh quick` all ok; `tools/owner_sites.sh --check` ok.
**For a later split:** keep `tools/split_check.py` and the manifests `docs/slices/S20-split-combat.toml` and `S20-split-vehicle.toml` as the
pattern (they stay in the repo, S20-5 (A)). A file with `tests.rs` in its name is hidden from `tools/owner_sites.sh` (see Review).
**Not done and deferred:** optional Build C (move `world.rs` inline tests to `world_tests.rs`); S20b (`skirmish.rs`, content `vehicle.rs`,
`match_node.rs`). Owner questions S20-1..7 run on (A) ("(A) assumed" in `docs/TODO.md`). Old slice docs citing `combat.rs:N` are history.

## What was built
A pure move: no function body, TOML, save, protocol or layout change. Children use `use super::*;`; the facade keeps its doc and `use`
block and re-exports each child's free items with `pub use` / `pub(crate) use` globs, so no other file changed a path (`lib.rs` is
untouched). Layout rule S20-1 (A): the facade stays the parent file, children sit in a same-named directory (as `ai.rs` and `ai/`).
- **`crates/sim/src/combat.rs`** (5455 lines) is now a 479-line facade (module doc, `use` block, `LOS_TRIES`, `SWEEP_POOL`, `GRAVITY`,
  `Engage`, target marks, `valid_target`, focus) plus `combat/`: `fire.rs` (aim, fire, `SatU16`, `pct_of`, `training_of`), `mortar.rs`,
  `launcher.rs`, `ballistics.rs` (`Blow`, `BallisticEvent`, `capsule`, `seg_seg`, `FlightCtx`, `fly`), `blast.rs` (`Explosion`, `Burst`,
  `DamageCtx`, `Fallen`, `hurt`, fragments, `add_suppression`, `covered`), `hits.rs`, `casualty.rs` (the old `impl MatchState` split in
  two, old lines 3456-4023 and 4025-4516), `status.rs` and `tests.rs` (13 tests, de-indented).
- **`crates/sim/src/vehicle.rs`** (3656 lines) is now a 742-line facade (header, imports and `VehicleState` byte-identical, so a save
  reviewer sees no diff in the saved types) plus `vehicle/`: `geometry.rs`, `block.rs`, `drive.rs`, `upkeep.rs`, `follow.rs` and
  `tests.rs` (12 tests, de-indented).
- **Visibility.** 12 (combat) + 6 (vehicle) private items that a sibling or `tests` uses became `pub(super)` (in a child that is
  `pub(in crate::combat)` or `crate::vehicle`: the scope the item had in one file). No item became `pub(crate)` or `pub`.
- **`tools/split_check.py`** (python3 -I, stdlib) with manifests `docs/slices/S20-split-combat.toml` and `S20-split-vehicle.toml`: a
  token-level proof that every old line landed in exactly one new place (coverage; tokens with indentation, line breaks and trailing
  commas ignored; every `pub(super)` named in the manifest; the directory holds only the manifest's files).
- **`tools/owner_sites.sh`** now walks subdirectories. Before, a split into folders would have hidden 9 owner-comparison sites from the
  sweep while `--check` still passed (it only reports sites missing from the table). `docs/slices/S17-sites.md` file keys updated
  (`combat/fire.rs`, `combat/ballistics.rs`, `combat/launcher.rs`, a new row for `combat/casualty.rs`, `vehicle/upkeep.rs`,
  `vehicle/follow.rs`; line numbers refreshed): still 318 sites, 262 owner and 56 sight, as before.
- **Commits.** Each moved group is its own commit (A2 tests, A3 status, A4 casualty, A5 hits, A6 blast, A7 ballistics, A8 launcher, A9 mortar,
  A10 fire; B1 tests, B2 follow, B3 upkeep, B4 drive, B5 block, B6 geometry), bottom-up so no `pub(super)` was needed before its user moved.

## Checks (all breakage-only; no balance runs)
- `python3 -I tools/split_check.py docs/slices/S20-split-combat.toml` and `S20-split-vehicle.toml`: 0 problems.
- Test-name list (`cargo test --release --workspace -- --list`): identical before and after, 1546 names.
- Kessel Ridge 40 set (seeds 1-20, both bases, 45 min): `tools/neutral.py` **same 40/40** against `6a331cb`, and the per-match `hash` equal
  to main's in every match (a pure move cannot change the state hash).
- `tools/check.sh quick`: fmt, clippy `-D warnings`, tests of changed crates, `tools/owner_sites.sh --check`: all ok. Owner site count
  unchanged (262 owner, 56 sight).

## Deviations from the plan
- B2 is `follow` and B3 is `upkeep` in commit order (853b295, 9b85bf8); the spec table lists upkeep before follow. The result is the same.
- Optional Build C (world.rs tests) not built (S20-3 (A) made it optional); `world.rs` is unchanged.
- No other deviation was reported; the `pub(super)` edits are the planned 12 + 6.

## Unfinished
- **Build C:** move `crates/sim/src/world.rs` `mod tests` (3211-7577 at `6a331cb`) to `world_tests.rs`; zero code risk, 7577 -> about 3213 lines.
- **S20b:** `skirmish.rs`, `sdk/crates/content/src/vehicle.rs`, `crates/godot-bridge/src/match_node.rs`. Most of their bulk is single 600-950
  line functions, so a split needs body edits (helper extraction) and its own proof (CLI JSON goldens, content BASELINE, Godot headless).
- Two stale `combat.rs` mentions in comments (`gunnery.rs:873`, `game.rs:3067`; the code is now in `combat/mortar.rs`): the orchestrator fixes
  these two comments.

## Review (independent, `crates/sim/src/` gate)
Nothing behavioural: the checker output and the visibility list were read, not the 9000 moved lines. Low items, none fixed:
- Two intra-doc links `` [`drive`] `` (`vehicle.rs:23`, `vehicle/drive.rs:7`) are now ambiguous between a module and a function for rustdoc.
  CI does not run `cargo doc`. The fix is `` [`drive()`] `` but it changes a moved comment, so it was left.
- `split_check.py` could be stricter: a trailing comma dropped in `(x,)` to `(x)` and the visibility of the glob re-exports are not compared.
- The `/tests\.rs$` exclusion in `tools/owner_sites.sh` hides any file named `tests.rs` from the sweep (intended for the moved test
  modules; a production file with that name would be missed).
- Stale `combat.rs` comment mentions (above).
