# S20: split the largest source files (plan)

Status: **plan**, written 2026-12-02 on `s20-build` from main `6a331cb`. Nothing here is built. File:line refer to
`6a331cb`. Owner rules: no balance runs; the slice is neutral by construction (a pure move: no function body, TOML,
save, protocol or layout change). Owner questions S20-1..7 (section 8) proceed on (A).

## 0. Why, and what was weighed

PR 13 reviewers: "combat.rs / vehicle.rs could be split". The six largest files at `6a331cb`:

| File | Lines | Shape | In S20? |
|---|---|---|---|
| `crates/sim/src/world.rs` | 7577 | non-test 1-3210 (one `impl World` 584-3106 with `step_in_pool` 998-1724, 727 lines); inline `mod tests` 3211-7577 (4367 lines, 50 tests) | **optional Build C**: move the inline tests to `world_tests.rs` only |
| `sdk/crates/cli/src/skirmish.rs` | 6190 | observers (`S10cSeen` 2086, `ArmourTally` 2567), `skirmish()` 3022-3421, reports 3442-4181, many-match 4961-5701, tests 5791 | later (S20b) |
| `crates/sim/src/combat.rs` | 5455 | 8 section rules; 9 `impl MatchState`/free-fn groups; tests 4679-5455 | **yes (Build A)** |
| `sdk/crates/content/src/vehicle.rs` | 4598 | `VehicleDef::validate` 1442-2384 (943 lines, one fn), `lower_vehicle` 3669-4014, `check_vehicle` 4166-4598 | later (S20b) |
| `crates/godot-bridge/src/match_node.rs` | 4381 | `impl MatchRuntime` 1186-4236; `state_dict` 1932-2783 (852 lines, one fn), `handle_intent` 3601-4211 | later (S20b) |
| `crates/sim/src/vehicle.rs` | 3656 | 6 section rules; state, geometry, block layer, drive, path following; tests 3134-3656 | **yes (Build B)** |
| `crates/sim/src/ai/fort.rs` | - | owned by S19 (the whole `ai/` directory) | no |

combat.rs and vehicle.rs split cleanly along their own section rules into whole items and whole `impl` blocks: a
pure move. The three files deferred to S20b are dominated by single 600-950 line functions; a useful split there needs
helper extraction (body edits), a different proof regime (content BASELINE, Godot headless, CLI report goldens) and
review. world.rs's code half has the same problem (`step_in_pool`) and holds the save layout and the hash, so S20 only
moves its tests out (zero code risk, 7577 -> ~3213 lines). Recommendation: A and B mandatory, C optional, the rest
S20b ("a couple of slices").

## 1. Scope and non-goals

In: combat.rs into a facade plus 9 children; vehicle.rs into a facade plus 6 children; optional world.rs tests move;
the sweep fix (`tools/owner_sites.sh`, `docs/slices/S17-sites.md`); a move checker (`tools/split_check.py`) with one
manifest per file. Not in: renames, body edits, reordering inside a group, new `pub` items, test edits beyond
de-indenting a moved test module, `SAVE_VERSION`/`PROTOCOL_VERSION`, TOML, Godot, any other crate. Old slice docs
that cite `combat.rs:N` are history pinned to their commits and stay as written.

**Layout rule (S20-1 A).** Keep the parent file as the facade, children in a same-named directory: `combat.rs` +
`combat/*.rs`, `vehicle.rs` + `vehicle/*.rs` (the style of `ai.rs` + `ai/`). `lib.rs` (`pub mod combat;` line 43,
`pub mod vehicle;` 81, `pub use vehicle::{..}` 120) does not change. The facade keeps its module doc, its whole
`use` block byte-identical, and the shared head of the file.

**Wiring rule (S20-2 A).** Each child begins with a `//!` line naming its part and `use super::*;` (a glob of the
facade, which includes the facade's private imports and private items). The facade adds, after its `use` block,
`mod child;` lines, `#[cfg(test)] mod tests;`, and a glob re-export per child that has free items:
`pub use self::child::*;` when the child has a `pub` item, else `pub(crate) use self::child::*;`. A glob re-export
gives each item the lower of the two visibilities, so nothing widens; children that hold only `impl MatchState`
methods get no re-export (methods need none). Every path `crate::combat::x`, `crate::vehicle::x`,
`frontline_sim::vehicle::x` keeps working (externally used: `SatU16`, `training_of`, `suppress_aim`, `pct_of`,
`round_ttl`, `add_suppression`, `BallisticEvent`, `Blow`, `DamageCtx`, `Burst`, `FireCtx`, `FlightCtx`, `Explosion`,
`Fallen`, `capsule`, `seg_seg`, `fly`, `hurt`, `tri`, `spawn_combat`, `frag_share_for_test` (world.rs 6102);
`DriveCtx`, `drive`, `node_at`, `sample_ground`, `yaw_dir`, `v3`, `Basis`, `BlockLayer`, `Footprint`, `piece_half`,
`frame_of`, `Geo`, `Obstacles`, `settle`, `hold_vehicle` and all state types). Verified on a toy crate with rustc
1.99 (edition 2024, `-D warnings`, lib and `--test`): the facade<->child glob cycle resolves, a sibling reaches a
`pub(super)` fn and a `pub(super)` method, `tests` reaches `pub(super)` items through `use super::*`, and facade
imports used only by children raise no `unused_imports`.

**Visibility rule.** A private item that a sibling or `tests` uses becomes `pub(super)`. In a child, `pub(super)` is
`pub(in crate::combat)`: exactly the scope the private item had in the single file. No item becomes `pub(crate)` or
`pub`. Private items of the facade need nothing (children see them).

## 2. The splits

### 2.1 combat.rs (5455 lines -> facade ~485 + 9 children)

| Module | Lines now | First .. last item | Moves | Visibility changes |
|---|---|---|---|---|
| `combat.rs` (facade) | 1-463 | module doc .. `impl MatchState { update_focus }` | stays: doc, `use` 106-128, `LOS_TRIES`, `SWEEP_POOL`, `GRAVITY`, `Engage`, `engage*`, `suppress_*`, `steady`, `small_arms_of`, `Mark`, `aim_point`, `body_point`, `VMark`, `build_vmarks`, `vehicle_aim`, `build_marks`, `range_sq`, `valid_target`, focus | adds 9 `mod`, `#[cfg(test)]`, 4 re-export lines |
| `combat/fire.rs` | 465-1062 | rule "aim + fire", `FireCtx` .. `fire_round` | aim and fire, search, spread, cadence, `SatU16`, `pct_of`, `training_of` | `is_still`, `muzzle`, `spread_pct`, `interval_ceil` |
| `combat/mortar.rs` | 1064-1354 | rule "mortars", `impl MatchState { fire_mortars` .. `end_mission }` | mortar fire missions | none |
| `combat/launcher.rs` | 1356-2087 | rule "launchers", `fire_launchers` .. `fire_launcher` | launchers, rifle grenades, single-shot AT, pick-up | none |
| `combat/ballistics.rs` | 2089-2590 | `spawn_rounds` .. `fly` | spawning, `Blow`, `BallisticEvent`, `capsule`, `seg_seg`, `FlightCtx`, `Near`, `first_box`, `fly` | `VEHICLE_SPHERE_PAD_M`, `box_before` |
| `combat/blast.rs` | 2591-3454 | rule "damage", `Explosion` .. `covered` | `Explosion`, `Burst`, `DamageCtx`, `Fallen`, `hurt`, `hurt_by`, frag budget, `burst`, `out_of_box`, `fragments`, `add_suppression`, `covered` | `frag_share`, method `burst`, `covered` |
| `combat/hits.rs` | 3456-4023 | `round_class` .. `suppress_riders` | first half of the `impl MatchState` 3456-4516: `round_class`, `base_class`, `event_blast`, `apply_blows`, `suppress_riders`; **adds the closing `}`** | none |
| `combat/casualty.rs` | 4025-4516 | `kill` .. `down` | second half: `kill`, `leave_squad`, `mine_loss`, `fall`, `finish`, credit, `resolve_falls`, `bump_s12`, `down`; **adds `impl MatchState {`** | methods `mine_loss`, `fall`, `resolve_falls` |
| `combat/status.rs` | 4518-4677 | rule "status", `StatusCtx` .. `spawn_combat` | status stage (small; a stage of its own in the module doc) | none |
| `combat/tests.rs` | 4681-5454 | `use super::*;` .. last test | body of `mod tests { }`, de-indented 4 spaces; 13 tests, names stay `combat::tests::*`; drops 4679-4680 and 5455 | none |

Blank lines 464, 1063, 1355, 2088, 3455, 4024, 4517, 4678 fall between parts. Re-exports: `pub(crate) use` for
`fire`, `ballistics`, `status`; `pub use self::blast::*` (`MAX_FRAG_RAYS_PER_TICK` is `pub`, 2729). No re-export for
`mortar`, `launcher`, `hits`, `casualty` (methods only). 12 `pub(super)` edits; tests reach `muzzle`,
`interval_ceil`, `box_before`, `burst`, `covered` through them. No shared `const` needs a new home: the shared
ones (`SWEEP_POOL`, `GRAVITY`, `body_point`, `valid_target`) are in the facade already. No macros, no `#[path]`, no
`include_str!`, no `line!`/`module_path!`.

### 2.2 vehicle.rs (3656 lines -> facade ~742 + 6 children)

| Module | Lines now | First .. last item | Moves | Visibility changes |
|---|---|---|---|---|
| `vehicle.rs` (facade) | 1-729 | module doc .. `impl VehicleState { validate }` | stays: doc, `use` 69-89, `TRACK_SAMPLES`, `MAX_VEHICLE_CIRCLES`, `AmmoChoice`, `Seat`, `GunState`, `Slot`, `Served`, `MgState`, `CrateDrop`, `VehicleState` (saved: its diff stays empty), `Unload`, `Trip`, `impl VehicleState` | adds 6 `mod`, `#[cfg(test)]`, 4 re-export lines |
| `vehicle/geometry.rs` | 731-1316 | rule "geometry", `v3` .. `node_at` | `v3`, `yaw_dir`, `ShieldGeo`, `slot_box`, `Geo`, `Basis`, `BoxFrame`, `VehicleFrame`, `frame_of`, `Ground`, `sample_ground`, `GroundPose`, `ground_pose`, `grade_pct`, `approach` | `grade_pct`, `approach` |
| `vehicle/block.rs` | 1318-1838 | rule "block layer", `BlockLayer` .. `impl Obstacles` | block layer, pieces, `Footprint`, `segment_any`, `near_line`, `VehicleDerived`, `Obstacles` | `near_line`; field `BlockLayer::ditch_dm` (test 3568 reads it) |
| `vehicle/drive.rs` | 1840-2107 | rule "drive", `DriveCtx` .. `settle` | `DriveCtx`, `drive`, `blocked`, `settle` | none |
| `vehicle/upkeep.rs` | 2216-2521 | `impl MatchState { vehicles_counted` .. `make_wreck` | first part of `impl MatchState` 2216-2676: count, index, wreck and piece blocks, `rebuild_vehicle_derived`, `make_wreck`; **adds the closing `}`** | none |
| `vehicle/follow.rs` | 2109-2214, 2523-3132 | rule "path following", `request_vehicle_path` .. `push_out` | path helpers, road factors (`on_road`, `road_top`, `throttle_for`), `Repath`; then **`impl MatchState {` added** + `move_vehicles` (2523-2676), `Follow`, `lay_pivot`, `wheeled_gives_up`, `follow`, `wheeled_controls`, `yield_cap`, `push_out` | `on_road` (drive 1930), `push_out` (tests) |
| `vehicle/tests.rs` | 3136-3655 | `use super::*;` .. last test | body of `mod tests { }` de-indented; 12 tests stay `vehicle::tests::*`; drops 3134-3135, 3656 | none |

Blank lines 730, 1317, 1839, 2108, 2215, 2522, 3133 fall between parts. Re-exports: `pub use` for `geometry`,
`block`, `drive`, `follow` (`follow` has only `pub(crate)` items: `pub(crate) use`); none for `upkeep`. 6 visibility
edits (5 fns, 1 field). `vehicle.rs` keeps `VehicleState` and its serde derives untouched, so a save reviewer sees no
diff in the saved types.

### 2.3 Optional Build C: world.rs tests

Move `mod tests` 3213-7576 (body) to `crates/sim/src/world_tests.rs`, declared as `#[cfg(test)] #[path =
"world_tests.rs"] mod tests;` in place of 3211-3212 and 7577 (the pattern of the 34 `*_tests.rs` already declared at
3108-3209). Test names stay `world::tests::*`; the sweep already skips `*_tests.rs`. A later split of that test file
by topic is S20b.

## 3. Tooling fixes

1. **`tools/owner_sites.sh` line 21** lists `ls ./*.rs ai/*.rs`: `combat/*.rs` and `vehicle/*.rs` would drop out
   silently and `--check` would still pass (it only reports sites missing from the table). Replace with
   `files=$(find . -name '*.rs' | LC_ALL=C sort | grep -v '_tests\.rs$' | grep -v '/tests\.rs$' | grep -v '^\./scenarios\.rs$')`.
   `${f#./}` then gives `combat/fire.rs`, `ai/fort.rs` (same keys as today for `ai/`). Header comment lines 15-17:
   add "`tests.rs` child modules" to the left-out test files; line 29: "(combat.rs, ...)" stays as history.
   The awk test-block logic needs no change: `#[cfg(test)]` + `mod tests;` (no `{`) hides nothing, and the moved
   test bodies are excluded by file name. The `--check` row regex already accepts `/` in a file key.
2. **`docs/slices/S17-sites.md`**: sites that move get the new file key and current line. At `6a331cb` the sweep
   prints these combat/vehicle sites (row line in S17-sites.md -> new key):
   `combat.rs:529` (search; rows 36, 293) -> `combat/fire.rs`; `combat.rs:2427` (fly; row 37) ->
   `combat/ballistics.rs`; `combat.rs:1488`, `1911` (rows 294, 295) -> `combat/launcher.rs`; `combat.rs:4113`,
   `4471` (`seen_by: c.seen_by,`, today matched by row 290's text) -> **new row** `combat/casualty.rs` Carry;
   `vehicle.rs:2226` (row 146) and `vehicle.rs:2456` (row 324) -> `vehicle/upkeep.rs`; `vehicle.rs:3064` (row 147)
   -> `vehicle/follow.rs`. Rows 286-292 (`combat.rs:254..456`) keep the key `combat.rs`; refresh their line numbers
   (+~16 from the facade's new lines). Regenerate numbers from `tools/owner_sites.sh` output (S20-6 A).
3. **New `tools/split_check.py`** and manifests `docs/slices/S20-split-combat.toml`, `S20-split-vehicle.toml`
   (`S20-split-world.toml` for C): section 6.
4. **`docs/STATE.md`**: rows "Infantry combat", "Small arms", "Vehicles" name `combat.rs`/`vehicle.rs`; add
   "(+ `combat/`)", "(+ `vehicle/`)" and one S20 line. `lib.rs` module doc stays valid (module names unchanged).
5. Checked and unaffected: `tools/check.sh`, `ptest.py`, `test_neutral.py`, `neutral.py`, `outline.sh` (works per
   file), `batch.sh`, `verify.sh`, `.github/workflows/ci.yml` (no `paths:` filter), `deny.toml`, benches,
   `crates/*/tests` (`tests/combat.rs` is a different file), Godot (no Rust paths). No `#[path]`/`include_str!` in
   either file.

## 4. Proof plan (exact commands, from `/home/user/wt-s20`)

Base artefacts first, on the untouched tree at `6a331cb` (Build A does this; Build B copies `target/s20/base`):

```
mkdir -p target/s20/base
cargo test --release --workspace -- --list --format terse 2>/dev/null | sort > target/s20/tests-base.txt
tools/owner_sites.sh | sed -E 's#^(combat|vehicle|world)(/[a-z_]+)?\.rs:[0-9]+:#\1:#; s#^([^:]+):[0-9]+:#\1:#' | sort > target/s20/sites-base.txt
tools/owner_sites.sh --count > target/s20/count-base.txt          # owner 262 sight 56
cargo build --release -p frontline-cli
tools/batch.sh target/s20/base/skirmish40.json -- skirmish --ai-vs-ai --seed 1 --seeds 20 --both-bases --summary --minutes 45 --jobs 3
```

After each stage (same commands into `target/s20/new*`), all must hold:

1. `python3 -I tools/split_check.py docs/slices/S20-split-combat.toml` (and `-vehicle`, `-world`): exit 0.
2. `diff target/s20/tests-base.txt target/s20/tests-new.txt` empty (same test names); `tools/check.sh tests`:
   1515 passed, same ignored count as main.
3. `diff target/s20/sites-base.txt target/s20/sites-new.txt` empty; `--count` equal; `tools/owner_sites.sh --check`
   exit 0.
4. `tools/check.sh quick 6a331cb`: fmt, clippy `-D warnings` (workspace, all targets), owner sites, release tests.
5. Kessel Ridge 40 set: `python3 -I tools/neutral.py target/s20/base target/s20/new` passes (it ignores `hash`), and
   the hashes are equal: `python3 -I -c 'import json,sys; h=lambda p: sorted((m["seed"],m["side"],m["hash"]) for m in json.load(open(p))["per_match"]); sys.exit(h(sys.argv[1])!=h(sys.argv[2]))' target/s20/base/skirmish40.json target/s20/new/skirmish40.json`.
   (The binary's symbols change with module paths, so `batch.sh` will replay, not hit its cache: expected.)
6. `git diff --name-only 6a331cb` lists only the stage's files (section 5) plus the four tooling/doc files;
   `git diff 6a331cb -- crates/sim/src/world.rs crates/net sdk mods godot` empty for A and B.
7. Orchestrator: `tools/check.sh full` (bridge build, four Godot headless tests) once, after the last stage.

## 5. Stages

Two agents may work in parallel (separate worktrees, `CARGO_BUILD_JOBS=2` each while S19 builds too); else A then B.
Each moved group is its own commit (`S20 A3: move combat blast to combat/blast.rs`), and each commit must pass
`cargo check -q -p frontline-sim --all-targets` so bisect stays useful. Order bottom-up (tests first, then the
lowest group), so earlier groups never need a `pub(super)` before their user moves.

- **Build A (combat)**, owns: `crates/sim/src/combat.rs`, `crates/sim/src/combat/{fire,mortar,launcher,ballistics,
  blast,hits,casualty,status,tests}.rs`, `docs/slices/S20-split-combat.toml`, `tools/split_check.py`,
  `tools/owner_sites.sh`, the combat rows of `docs/slices/S17-sites.md`. Commits: A0 base artefacts (no commit);
  A1 tooling (`owner_sites.sh` find, `split_check.py`, manifest); A2-A10 one per child; A11 S17-sites rows; proof 1-6.
- **Build B (vehicle)**, owns: `crates/sim/src/vehicle.rs`, `crates/sim/src/vehicle/{geometry,block,drive,upkeep,
  follow,tests}.rs`, `docs/slices/S20-split-vehicle.toml`, the vehicle rows of `S17-sites.md` (rows 146, 147, 324:
  no hunk overlaps A's rows 36-37, 286-295). B rebases on A1 before its checks (it needs the sweep fix and the
  checker). Commits B1-B6 one per child, B7 rows; proof 1-6.
- **Build C (optional, world tests)**, owns `crates/sim/src/world.rs` (lines 3211-7577 only),
  `crates/sim/src/world_tests.rs`, `docs/slices/S20-split-world.toml`. After A1. One commit.
- **Review** (gate fires: `crates/sim/src/`): reads the checker output and the visibility list, not 9000 moved
  lines. **Docs**: `docs/STATE.md` lines (3.4), `docs/slices/S20-log.md`.

Move mechanics: the Build agent writes the children with a small throwaway script driven by the manifest (cut line
ranges, add the declared lines), then applies the `pub(super)` edits and `cargo fmt`. Rebasing onto a new main is then
a re-run, not a merge of moved text. History: the facade keeps its path and history; for moved lines use
`git blame -w -C -C <child>` and `git log -L`. A `git mv` of the biggest part would not help here (the facade path
stays, so git sees no rename), and a `mod.rs` rename (S20-1 B) only renames the facade.

## 6. Safety check: `tools/split_check.py` (python3 -I, stdlib only)

`python3 -I tools/split_check.py MANIFEST [--verbose]`; exit 0 when every check holds, 1 with a report. Manifest (TOML,
`tomllib`):

```
base = "6a331cb"
old = "crates/sim/src/combat.rs"
drop = [4679, 4680, 5455]                  # old lines not carried (the inline test module's shell)
pub_super = ["is_still", "muzzle", ...]    # names that may gain pub(super) (fields as "BlockLayer.ditch_dm")
[[part]]
to = "crates/sim/src/combat.rs"
lines = [1, 463]
[[part]]
to = "crates/sim/src/combat/hits.rs"
lines = [3456, 4023]
close = "}"                                # declared lines appended after the part
[[part]]
to = "crates/sim/src/combat/casualty.rs"
lines = [4025, 4516]
open = "impl MatchState {"                 # declared lines put before the part
```

Steps:
1. Read the old file with `git show BASE:OLD`. **Coverage**: every non-blank old line is in exactly one part or in
   `drop`; parts do not overlap.
2. **Tokens**: tokenise with `//[^\n]*|"(?:\\.|[^"\\])*"|\w+|\S` (a comment is one token, its text trimmed), then
   drop a `,` token right before `)`, `]` or `}` (rustfmt adds or removes trailing commas when it re-wraps). Tokens
   ignore indentation and line breaks, so de-indenting the test module and rustfmt re-wrapping cannot fail the check,
   while any changed identifier, literal, operator or comment does.
3. **Declared new lines**, removed from each new file before tokenising: lines matching
   `^\s*(pub(\(crate\))?\s+)?mod\s+\w+;$`, `^\s*#\[cfg\(test\)\]$` directly before `mod tests;`,
   `^\s*(pub(\(crate\))?\s+)?use\s+self::\w+::\*;$`, a child's leading `use super::*;` and `//!` lines (not in the
   facade, whose `//!` doc is old text). The facade's `#[cfg(test)]` and `#[path = ...]` for C likewise.
4. **Visibility**: in the new text, every `pub(super)` must precede `fn NAME`, `const NAME`, a field `NAME:` or a
   method, with NAME in `pub_super`; report extras and unused entries. Then delete the `pub(super)` tokens. No other
   visibility token may differ (a `pub(crate)` or `pub` added shows up as a token mismatch).
5. **Equality**: for each new file, its remaining token list must equal the concatenation, in manifest order, of
   `open` + part tokens + `close` for its parts. Report the first differing token with old line and new file:line.
6. **Inventory**: the set of files under the old file's directory module (`combat/`) equals the manifest's `to` set;
   `git diff --name-only BASE` has no file outside the manifest's `to` set plus a declared `extra` list.
Size: about 120 lines. It stays in `tools/` for S20b and any later split (S20-5 A).

## 7. Risks

- **Glob lints.** `pub use self::x::*` with no `pub` item in `x` warns "glob import doesn't reexport anything";
  section 2 picks `pub`/`pub(crate)` per child for that reason. If rustc 1.99 still warns on a glob, fall back to an
  explicit list for that child (S20-2 B), declared in the manifest. A private facade item with the same name as a
  child's glob-exported item would trip `hidden_glob_reexports`: none exists (names checked).
- **Silent sweep loss.** Without the `owner_sites.sh` fix, `--check` passes while 9 sites go unlisted; proof 3
  (site multiset equal before/after) catches it.
- **rustfmt churn** in the de-indented `tests.rs` (lines wrapped at 100 columns re-join): handled by the token check;
  `git blame -w`. `cargo fmt` may also sort the new `mod`/`use` lines: declared lines, ignored.
- **Merge with S19.** S19 owns `ai.rs`, `ai/*`, `tuning.rs`, `setup.rs`, none of S20's moved files; S19 has no
  commits yet. Shared files: `tools/owner_sites.sh` (S20 changes line 21 only) and `S17-sites.md` (S19 may refresh
  `ai.rs` rows; different hunks). If S19 lands first and touched combat.rs or vehicle.rs, re-run the scripted move
  on the new base instead of resolving conflicts in moved text.
- **Hidden behaviour.** Determinism cannot change from moving items (no float, no HashMap, no `line!`, serde by
  field names); proof 5 confirms. Inlining across the new module boundary is the same crate and codegen unit set.
- **Build load.** Each per-commit `cargo check` is incremental (~1 min); the full proof is one `check.sh tests` and
  one 40 set per stage. No balance runs.
- **Old docs** citing `combat.rs:N` drift further; they are history and pinned to commits.

## 8. Owner questions (the work proceeds on A; none needs Eva before building)

- **S20-1 Layout.** (A) facade file + directory (`combat.rs` + `combat/`), as `ai.rs` + `ai/`; keeps paths, history
  and the sweep keys of the shared head. (B) `combat/mod.rs` (`git mv`), every key and doc path changes.
- **S20-2 Wiring.** (A) children `use super::*;`, facade glob re-exports; the facade's `use` block stays byte-identical,
  ~2 new lines per child. (B) explicit `use` lists per child and explicit re-exports: ~150 new lines, more review.
- **S20-3 world.rs.** (A) optional Build C in this slice: tests out to `world_tests.rs` only. (B) leave world.rs to
  S20b. (C) also split `step_in_pool` now (body edits; not a pure move).
- **S20-4 The other big files** (`skirmish.rs`, content `vehicle.rs`, `match_node.rs`). (A) a later slice S20b that
  allows helper extraction with its own proof (CLI JSON goldens, content BASELINE, Godot headless). (B) include them
  now as pure moves of whole items (little gain: their bulk is in single functions).
- **S20-5 Checker.** (A) keep `tools/split_check.py` and the manifests in the repo. (B) delete after merge.
- **S20-6 Site table numbers.** (A) refresh line numbers of every row of a touched file. (B) change keys only.
- **S20-7 Children size floor.** (A) keep `combat/status.rs` (160 lines) and `vehicle/drive.rs` (268) as their own
  stages' modules. (B) fold status into `casualty.rs` and drive into `follow.rs` to stay within 300-900 lines.
