# S19: AI tunables into TOML (plan)

Status: **plan**, written 2026-12-02 from `main` at `6a331cb` (PR 13 merged; SAVE 35, PROTOCOL 18). Nothing here is built. Branch
`s19-build`, worktree `/home/user/wt-s19`. Pattern: `S12-wounds-medics.md`, `S16-second-map.md`. Owner rule in force (2026-11-25): "no
balance runs for now; build the architecture so balance is easy to fix later (tunables in data/config)". So: no Tune stage, no 480 set,
no default changed. **S19 on every map = `<BASE>` (`6a331cb`)**, proven by per-match records.

## 0. Why this item, and what was weighed
- **Source.** PR 13 reviewers: "About 100 named AI constants could move to `[ai.*]` TOML". `docs/modding/tuning.md:3` says every gameplay
  number lives in TOML; the AI commander is the largest exception. A later balance pass (B4) can then move an AI number with a `-o`
  override file and `tools/autotune`, with no Rust build and no save bump per key.
- **What is there** (counted, section 2): `crates/sim/src/ai.rs` and `ai/*.rs` hold **164** named constants (the grep in the slice
  prompt finds 158; six more are `pub(super)`). **87** are scalar behaviour numbers (distances, times, shares, eye heights, small
  counts). **77** are structure: caps of saved arrays, enum indices, name tables, geometry tables, per-plan ray budgets, report windows.
- **The path exists.** 17 `[ai.*]` tables already run end to end (`tuning_table!`, `sdk/crates/content/src/tuning.rs:54`; `AiDef`
  `defs.rs:2315`; `AiSetup` `setup.rs:715`, copied whole at `setup.rs:2421-2450`; read at the point of use as
  `g.setup.rules.ai.<table>.<key>`, 266 such reads in the AI today). A key added to an existing table needs no change in `defs.rs`,
  `setup.rs` or the sim's plumbing. S19 is therefore mechanical: 87 keys, 87 constants deleted, about 200 read sites.
- **Weighed and not chosen.** (1) New `[ai.<area>.fine]` sub-tables with a struct-level `#[serde(default)]`: one place for defaults for
  free, but a second table per area for a modder to find, and `[ai.sweep]`-style names that no code area reads today (S19-2 (B)).
  (2) Inline numeric literals inside AI functions (about 70, section 2.4): each needs a name and a meaning first, which is design work,
  not a neutral move (S19-1 (B); follow-up **S19b**). (3) A global `static` config: refused; the setup is saved and hashed.

## 1. Scope and non-goals
**In:** the 87 constants of section 2.1 become keys of existing `[ai.*]` tables, each with a range checked at load and on an untrusted
save, a default equal to today's constant, a line in `mods/ww2/defs/rules/skirmish.toml` and a row in `docs/modding/tuning.md`; the
constants are deleted; SAVE 36; tests of section 7.
**Out:** any value change; any new rule or switch; inline literals (S19b); the 77 structural constants; `[ai]` top-level keys and
`[difficulty.*]`; presenter; net protocol; balance runs.
**Categories that qualify** (and why): a constant qualifies when changing it changes what the AI *decides* and no saved layout, loop
bound of a ray budget, or report definition depends on it.
- *Distances* (`_M`, `_DM`): arrival radii, stand-off and clear radii, step lengths, line lengths. *Times* (`_S`, one `_TICKS`): waits,
  stalls, give-ups. *Shares* (`_PCT`) and *stall multipliers* (`_X`). *Eye heights* (`_MM`) of the AI's own sight-line checks.
  *Small behaviour counts* with a precedent as keys (`[ai.guns] site_bearings`, `[ai.arty] post_rays`): `LOAD_TRIES`, `DUGOUTS_MAX`,
  `MIN_BOMBS`, `RING_N`, `CLEAR_STEPS`.
**Categories that stay constants:** `MAX_*` caps that size saved lists or bound an untrusted save (31); enum and index constants
(`END_*`, `AMBUSH_*`, `NO_POINT`, `FM_MODES`, 26); `*_NAMES` / `*_WHY` report tables (6); geometry tables (`AHEAD_M`, `POST_STEPS`,
`SPOTS`: arrays have no `u32` key form, 3); per-plan cost budgets that guard tick p99 (`PLAN_RAYS` 48, `MODE_CHECKS` 3, `SPOT_TRIES` 8,
`PROBE_MEN` 8, `FO_CANDIDATES` 15 = 5 x 3 of `POST_STEPS`, `SHELTER_SPOTS` 8; the S3b rule `tuning.rs:13-15`, 6); report windows that
define a counter, not a decision (`fort.rs:432` `REORDER_WINDOW_S`, `:434` `OVERDUE_S`, `:437` `OVERDUE_BARRIER_S`, `transport.rs:52`
`MEAS_TIMEOUT_S`: moving them would change what old targets mean, 4); one test constant (`guns.rs:1250` `SIZE`).

## 2. Inventory
### 2.1 The 87 keys (line numbers at `6a331cb`; value = today's constant = the key's default; group = Build stage of section 6)
| File:line | Constant | Value | Key | Range | Grp |
|---|---|---|---|---|---|
| `ai/fort.rs:130` | `LOAD_TRIES` | 2 | `ai.fort.load_tries` | 0..=8 | A |
| `ai/fort.rs:132` | `SITE_NEAR_M` | 6 m | `ai.fort.site_near_m` | 0..=100 | A |
| `ai/fort.rs:134` | `FACING_M` | 10 m | `ai.fort.facing_m` | 1..=500 | A |
| `ai/fort.rs:136` | `WALL_LEN_M` | 4 m | `ai.fort.gun_wall_len_m` | 1..=100 | A |
| `ai/fort.rs:154` | `WIRE_RETRY_M` | 25 m | `ai.fort.wire_retry_m` | 0..=500 | A |
| `ai/fort.rs:157` | `RUN_DRIVE_S` | 180 s | `ai.fort.run_drive_s` | 0..=3600 | A |
| `ai/fort.rs:162` | `REFUSED_S` | 300 s | `ai.fort.work_refused_s` | 0..=3600 | A |
| `ai/fort.rs:164` | `DUGOUTS_MAX` | 2 | `ai.fort.dugouts_max` | 0..=8 | A |
| `ai/fort.rs:169` | `WATCH_STALL_X` | 3 x | `ai.fort.watch_stall_x` | 1..=20 | A |
| `ai/fort.rs:170` | `WATCH_SLACK_S` | 60 s | `ai.fort.watch_slack_s` | 0..=3600 | A |
| `ai/fort.rs:173` | `WATCH_NEAR_M` | 12 m | `ai.fort.watch_near_m` | 0..=2000 | A |
| `ai/fort.rs:176` | `SHELTER_STEP_MM` | 250 mm | `ai.fort.shelter_step_mm` | 50..=5000 | A |
| `ai/breach.rs:65` | `EYE_MM` | 1500 mm | `ai.fort.wire_eye_mm` | 0..=3000 | A |
| `ai/breach.rs:66` | `WIRE_MARK_MM` | 500 mm | `ai.fort.wire_mark_mm` | 0..=3000 | A |
| `ai/breach.rs:68` | `STAGE_ARRIVE_M` | 10 m | `ai.fort.stage_arrive_m` | 1..=100 | A |
| `ai/breach.rs:72` | `SMOKE_SLACK_M` | 3 m | `ai.fort.smoke_slack_m` | 0..=100 | A |
| `ai/breach.rs:73` | `SMOKE_ARRIVE_M` | 3 m | `ai.fort.smoke_arrive_m` | 1..=100 | A |
| `ai/breach.rs:75` | `CHARGE_NEAR_M` | 6 m | `ai.fort.charge_near_m` | 0..=100 | A |
| `ai/fort.rs:138` | `BARRIER_LEN_M` | 20 m | `ai.obstacles.barrier_len_m` | 1..=500 | A |
| `ai/fort.rs:141` | `BUNKER_NEAR_M` | 40 m | `ai.obstacles.bunker_near_m` | 0..=2000 | A |
| `ai/fort.rs:144` | `OWN_BLOCKED_M` | 8 m | `ai.obstacles.own_blocked_m` | 0..=100 | A |
| `ai/fort.rs:146` | `SITE_TAKEN_M` | 2 m | `ai.obstacles.site_taken_m` | 0..=100 | A |
| `ai/fort.rs:149` | `FRONT_AT_SITE_M` | 20 m | `ai.obstacles.front_at_site_m` | 0..=2000 | A |
| `ai/fort.rs:152` | `FRONT_LAID_M` | 1 m | `ai.obstacles.front_laid_m` | 0..=100 | A |
| `ai/obstacles.rs:34` | `REFUSAL_KEEP_MIN_S` | 300 s | `ai.obstacles.refused_keep_min_s` | 0..=3600 | A |
| `ai/sweep.rs:65` | `SHORT_M` | 10 m | `ai.obstacles.sweep_short_m` | 0..=500 | A |
| `ai/sweep.rs:67` | `HOLD_M` | 10 m | `ai.obstacles.sweep_hold_m` | 0..=500 | A |
| `ai/sweep.rs:69` | `ARRIVE_M` | 8 m | `ai.obstacles.sweep_arrive_m` | 1..=100 | A |
| `ai/sweep.rs:71` | `STRONG_PCT` | 60 % | `ai.obstacles.sweep_strong_pct` | 0..=100 | A |
| `ai/sweep.rs:73` | `FILE_PAST_M` | 5 m | `ai.obstacles.file_past_m` | 0..=100 | A |
| `ai/sweep.rs:75` | `FILE_DONE_M` | 2 m | `ai.obstacles.file_done_m` | 0..=100, <= `file_past_m` | A |
| `ai/sweep.rs:78` | `FILE_GAP_M` | 3 m | `ai.obstacles.file_gap_m` | 1..=100 | A |
| `ai/sweep.rs:81` | `FILE_NEAR_M` | 30 m | `ai.obstacles.file_near_m` | 0..=2000 | A |
| `ai/sweep.rs:83` | `FILE_IN_M` | 2 m | `ai.obstacles.file_in_m` | 0..=100 | A |
| `ai/sweep.rs:85` | `STALL_X` | 3 x | `ai.obstacles.sweep_stall_x` | 1..=20 | A |
| `ai/sweep.rs:87` | `STALL_SLACK_S` | 60 s | `ai.obstacles.sweep_stall_slack_s` | 0..=3600 | A |
| `ai/demolish.rs:64` | `STAND_M` | 4 m | `ai.obstacles.demolish_stand_m` | 0..=100 | A |
| `ai/demolish.rs:66` | `ARRIVE_M` | 8 m | `ai.obstacles.demolish_arrive_m` | 1..=100 | A |
| `ai/demolish.rs:68` | `THERE_M` | 10 m | `ai.obstacles.demolish_there_m` | 1..=100 | A |
| `ai/demolish.rs:70` | `STALL_X` | 3 x | `ai.obstacles.demolish_stall_x` | 1..=20 | A |
| `ai/demolish.rs:72` | `STALL_SLACK_S` | 60 s | `ai.obstacles.demolish_stall_slack_s` | 0..=3600 | A |
| `ai.rs:1209` | `ENEMY_EYE_MM` | 1500 mm | `ai.armour.enemy_eye_mm` | 0..=3000 | B |
| `ai/armour.rs:18` | `CREW_WAIT_M` | 30 m | `ai.armour.crew_wait_m` | 0..=2000 | B |
| `ai/overwatch.rs:48` | `BACKOFF_M` | 40 m | `ai.armour.open_top_backoff_m` | 0..=2000 | B |
| `ai/overwatch.rs:50` | `AT_SPOT_M` | 6 m | `ai.armour.overwatch_at_spot_m` | 1..=100 | B |
| `ai/overwatch.rs:52` | `ON_TRACK_M` | 5 m | `ai.armour.overwatch_on_track_m` | 0..=100 | B |
| `ai/overwatch.rs:56` | `SPOT_GIVE_UP_S` | 20 s | `ai.armour.overwatch_give_up_s` | 0..=3600 | B |
| `ai/overwatch.rs:68` | `ENEMY_SIDE_M` | 150 m | `ai.armour.enemy_side_m` | 0..=2000 | B |
| `ai/overwatch.rs:59` | `BACKOFF_GAP_S` | 10 s | `ai.recon.backoff_gap_s` | 0..=3600 | B |
| `ai/overwatch.rs:62` | `CLEAR_SLACK_M` | 12 m | `ai.recon.clear_slack_m` | 0..=2000, > `ai.armour.overwatch_at_spot_m` | B |
| `ai/overwatch.rs:65` | `CLEAR_STEP_M` | 20 m | `ai.recon.clear_step_m` | 1..=500 | B |
| `ai/overwatch.rs:66` | `CLEAR_STEPS` | 16 | `ai.recon.clear_steps` | 1..=64 | B |
| `ai/guns.rs:64` | `GUN_EYE_MM` | 1200 mm | `ai.guns.eye_mm` | 0..=3000 | B |
| `ai/guns.rs:65` | `LOW_EYE_MM` | 450 mm | `ai.guns.low_eye_mm` | 0..=3000, <= `eye_mm` | B |
| `ai/guns.rs:67` | `BACK_OFF_M` | 60 m | `ai.guns.back_off_m` | 0..=2000 | B |
| `ai/guns.rs:69` | `RECREW_CLEAR_M` | 40 m | `ai.guns.recrew_clear_m` | 0..=2000 | B |
| `ai/guns.rs:71` | `PIT_HALF_M` | 2 m | `ai.guns.pit_half_m` | 1..=20 | B |
| `ai/transport.rs:42` | `MEET_REPATH_M` | 25 m | `ai.transport.meet_repath_m` | 0..=2000 | B |
| `ai/transport.rs:45` | `RIDER_EYE_MM` | 1800 mm | `ai.transport.rider_eye_mm` | 0..=3000 | B |
| `ai/truck.rs:45` | `SETTLE_M` | 40 m | `ai.truck.settle_m` | 0..=2000 | B |
| `ai/truck.rs:47` | `RING_M` | 25 m | `ai.truck.ring_m` | 0..=500 | B |
| `ai/truck.rs:49` | `RING_N` | 8 | `ai.truck.ring_n` | 1..=32 | B |
| `ai/truck.rs:51` | `FLEE_STEP_M` | 60 m | `ai.truck.flee_step_m` | 1..=2000 | B |
| `ai/truck.rs:53` | `CRATE_NEAR_M` | 12 m | `ai.truck.crate_near_m` | 0..=2000 | B |
| `ai/truck.rs:55` | `JOB_MAX_S` | 180 s | `ai.truck.job_max_s` | 1..=3600 | B |
| `ai/truck.rs:59` | `TRUCK_MM` | 2000 mm | `ai.truck.eye_mm` | 0..=5000 | B |
| `ai/mortar.rs:87` | `MIN_BOMBS` | 2 | `ai.mortar.min_bombs` | 1..=50 | B |
| `ai/mortar.rs:89` | `SPOT_CLEAR_M` | 50 m | `ai.mortar.spot_clear_m` | 0..=2000 | B |
| `ai/mortar.rs:92` | `STILL_TICKS` | 90 ticks | `ai.mortar.still_ms` = 3000 (ticks = ms x hz / 1000) | 0..=60000 | B |
| `ai/mortar.rs:94` | `ARRIVED_M` | 5 m | `ai.mortar.spot_arrived_m` | 1..=100 | B |
| `ai/arty.rs:150` | `FO_CLEAR_M` | 80 m | `ai.arty.fo_clear_m` | 0..=2000 | C |
| `ai/arty.rs:152` | `FO_ARRIVED_M` | 10 m | `ai.arty.fo_arrived_m` | 1..=100 | C |
| `ai/flame.rs:87` | `TARGET_CLEAR_M` | 6 m | `ai.flame.target_clear_m` | 0..=1000 | C |
| `ai/flame.rs:89` | `BUNKER_MANNED_M` | 4 m | `ai.flame.bunker_manned_m` | 0..=1000 | C |
| `ai/flame.rs:91` | `FAILED_NEAR_M` | 8 m | `ai.flame.failed_near_m` | 0..=1000 | C |
| `ai/flame.rs:94` | `STAGE_ARRIVE_M` | 6 m | `ai.flame.stage_arrive_m` | 1..=100 | C |
| `ai/flame.rs:95` | `STAND_ARRIVE_M` | 3 m | `ai.flame.stand_arrive_m` | 1..=100 | C |
| `ai/flame.rs:98` | `SAME_SPOT_M` | 2 m | `ai.flame.same_spot_m` | 0..=100 | C |
| `ai/flame.rs:100` | `WALK_PROGRESS_DM` | 10 dm | `ai.flame.walk_progress_dm` | 0..=1000 | C |
| `ai/medic.rs:65` | `STALL_S` | 120 s | `ai.medic.stall_s` | 1..=3600 | C |
| `ai/medic.rs:68` | `CARRY_CLEAR_M` | 30 m | `ai.medic.carry_clear_m` | 0..=2000 | C |
| `ai/medic.rs:70` | `FIELD_REACH_M` | 100 m | `ai.medic.field_reach_m` | 0..=2000 | C |
| `ai/medic.rs:73` | `FOLLOW_SLACK_M` | 20 m | `ai.medic.follow_slack_m` | 0..=2000 | C |
| `ai/riders.rs:63` | `ARRIVE_M` | 20 m | `ai.riders.arrive_m` | 1..=1000 | C |
| `ai/riders.rs:66` | `DROP_WAIT_S` | 5 s | `ai.riders.drop_wait_s` | 0..=3600 | C |
| `ai/supply.rs:49` | `RING_M` | 20 m | `ai.supply.hq_ring_m` | 0..=500 | C |
| `ai/supply.rs:52` | `TANK_SIDE_M` | 4 m | `ai.supply.tank_side_m` | 0..=100 | C |

### 2.2 Keys per table (old count -> new)
`ai.fort` 42 -> 60 (+18), `ai.obstacles` 52 -> 75 (+23), `ai.armour` 33 -> 40, `ai.recon` 6 -> 10, `ai.guns` 32 -> 37, `ai.transport`
19 -> 21, `ai.truck` 14 -> 21, `ai.mortar` 7 -> 11, `ai.arty` 34 -> 36, `ai.flame` 17 -> 24, `ai.medic` 9 -> 13, `ai.riders` 6 -> 8,
`ai.supply` 9 -> 11. Sum 87. Groups: **A 41, B 29, C 17**. No new name collides with a key of its table (checked against every `KEYS`
list; `ai.guns.recrew_clear_m` and `ai.armour.recrew_clear_m` are different rules in different tables).

### 2.3 The 77 that stay (section 1 says why)
Caps (31): `ai.rs:230,232,236,419,439`; `arty.rs:13,15`; `assault.rs:22,24`; `breach.rs:58,60,63`; `flame.rs:72,74,76,78`;
`fort.rs:52,55,196`; `guns.rs:59,61`; `mortar.rs:72`; `obstacles.rs:26,28,30,32,36`; `transport.rs:47,50`; `truck.rs:43,57`.
Indices (26): `ai.rs:234`; `ammo.rs:57-61`; `assault.rs:27-40`; `flame.rs:80-85`; `riders.rs:57-61`; `mortar.rs:145`. Name tables (6):
`ai.rs:796`, `ammo.rs:63`, `assault.rs:42`, `fort.rs:67,98,114`. Geometry tables (3): `ammo.rs:66`, `arty.rs:154`, `mortar.rs:97`.
Budgets (6): `arty.rs:69`, `assault.rs:46`, `mortar.rs:76,84`, `supply.rs:47`, `fort.rs:175`. Report windows (4): `fort.rs:432,434,437`,
`transport.rs:52`. Test (1): `guns.rs:1250`.

### 2.4 Inline literals (not in scope; follow-up S19b)
Counted in non-test AI code: 48 lines with `Fx::from_int(N)` / `from_milli(N)` / `from_ratio`, 22 lines with a literal radius in
`within_m` / `sq_m` (for example `ai.rs:3305` `+ Fx::from_int(10)`, `ai.rs:3472` `+ 40`; `fort.rs` alone has 18), and about 94 lines of
integer arithmetic with a literal, most of them unit conversions (`/ 100`, `/ 1000`, `* hz`). About 70 are behaviour numbers without a
name. S19b names them first (a neutral refactor), then moves them by this plan's method.

## 3. Data model
- **Tables.** No new struct, no new table. Each key is one more `u32` field of the existing `tuning_table!` struct of its area
  (`tuning.rs`: `AiArmourTuning` :431, `AiSupplyTuning` :1374, `AiTransportTuning` :1415, `AiReconTuning` :1528, `AiGunsTuning` :1567,
  `AiFortTuning` :1723, `AiObstacleTuning` :1890, `AiTruckTuning` :2143, `AiMortarTuning` :2594, `AiArtyTuning` :2869, `AiMedicTuning`
  :3225, `AiFlameTuning` :3628, `AiRidersTuning` :3836), written `key: lo..=hi = "d_s19_<table>_<key>",` with a doc line that keeps
  the constant's comment. The macro gives the range check and the `KEYS` entry; `TABLES` (:4006) and `check_tuning` (:4118) already
  list every table, so the keys reach `frontline-cli validate`, the schema and the generic content test with no further code.
- **Defaults in one place.** One function `d_s19_<table>_<key>() -> u32` per key is the only place a default is written in Rust. It is
  the serde default (a rules file without the key, such as the frozen `tests/fixtures/ww2_s3c`, loads today's value), and the table's
  `impl Default` (and `AiMortarTuning::legacy`, :2628) calls it instead of repeating the number. A helper macro
  `s19_defaults! { d_s19_fort_site_near_m = 6, ... }` (one line per key, one block after each table) keeps this to 87 lines. The sim
  holds no copy: the constant is deleted. `mods/ww2/defs/rules/skirmish.toml` restates each value with a comment (the mod's convention:
  "the mod restates the starting values", `tests/s10b_ai_content.rs:31`); test 7.1 pins shipped = default.
- **Cross checks** in `check_more` / `check_tuning`: `ai.guns.low_eye_mm <= eye_mm`; `ai.obstacles.file_done_m <= file_past_m`;
  `ai.recon.clear_slack_m > ai.armour.overwatch_at_spot_m` (the constant's own comment, `overwatch.rs:60-62`; cross-table, as
  `ai.assault.trench_line_m` at `tuning.rs:4128`). Lower bounds of 1 where 0 is nonsense: divisors (`ring_n`, `clear_step_m`), stall
  multipliers, arrival radii (a radius 0 never arrives), `min_bombs`, `shelter_step_mm` 50 (a step of 0 never ends the grid walk).
- **How the sim reads it.** A field of the match's own config: `MatchSetup.rules.ai.<table>` (`AiSetup`), reached through the
  controller's `self.g.setup` or the `s: &MatchSetup` a function already takes; a free function that has neither (the site scorers in
  `guns.rs:207,290`, lane helpers in `sweep.rs`) gets the table reference or the one value as a parameter. No `static`, no
  `thread_local`, no `const` fallback. Conversions stay where the constant was converted and are exact for every value in range:
  `Fx::from_int(X_M)` -> `Fx::from_int(t.x_m as i32)`; `within_m(a, b, X_M)` -> `within_m(a, b, t.x_m as i32)`; `X_S * hz` ->
  `t.x_s as u64 * hz`; `Fx::from_milli(X_MM)` -> `Fx::from_milli(t.x_mm as i32)`; `LOAD_TRIES` -> `t.load_tries as u8` (0..=8, so `+ 2
  <= MAX_FORT_TRIES` 16 holds, `fort.rs:4965`); `STILL_TICKS` -> `(t.still_ms as u64 * hz / 1000) as u16` (90 at the mod's 30 Hz; S19-4).
- **Tools.** `-o` files, `--rules-override`, `--ab`, `tools/ablate.sh` and `tools/autotune` address a key by its dotted path and need no
  change. `sdk/crates/cli/src/gun_trace.rs:21` copies `GUN_EYE_MM` "as in `ai/guns.rs`": Build B makes it read `ai.guns.eye_mm`.

## 4. Layout and versions
- **The setup changes, so SAVE changes.** `MatchSetup` is postcard bytes: saved, part of the state hash (`hash.rs:662-722`) and the
  `Ready` hash (`crates/net/src/lib.rs:71`). 87 more `u32` fields change the bytes of every setup, so a version-35 save no longer
  decodes. Precedents: B3 code, one key, SAVE 31 -> 32 (`world.rs:485`); S18's three `[teams]` keys rode the S16-S18 bump and
  re-blessed BASELINE (`resolved_defs.rs:238`). `fort.rs:158-161` says of `REFUSED_S`: "A constant: a tuning key would change the saved
  setup"; this slice pays that cost once for all 87.
- **One layout commit (stage L, section 6):** all 87 keys in `tuning.rs` with defaults and ranges, the TOML lines, **SAVE 35 -> 36**
  with a history line at `world.rs:497-504` ("36: S19, 87 AI keys in the setup: `[ai.fort]` 18, ... ; no state field"), BASELINE
  re-blessed (six values; the old ones `0xfd4cb255318ff14b, 0x4b86c15c1b14d70e, 0x1062569466d3d092, 0xfd4cb255318ff14b,
  0x2dc01e1d457558a6, 0x109f8d8cbaad746c` go into the comment), `snapshots/ww2_canonical.json` re-blessed (`BLESS=1 cargo test -p
  frontline-content --test resolved_defs`). After L the sim still uses its constants; Builds A-C change no layout.
- **PROTOCOL stays 18.** No wire message changes. Two builds that differ are already refused by `build_id` (commit, protocol, save;
  `net/src/lib.rs:60`) and by the `Ready` setup hash. Precedents: S13 31/16 and B3 32/16 added setup keys and kept the protocol.
  `protocol.rs:1377` asserts 18 and stays.
- **State hash values change** (the setup bytes are hashed), so per-match `hash` differs from `<BASE>`; `tools/neutral.py` ignores
  `hash` (`MATCH_IGNORED`) and compares every other field. Any test that pins a literal match hash is re-blessed in stage L only.

## 5. Neutral proof
The base set is played once from the untouched worktree, before stage L edits anything (`tools/batch.sh` caches by binary and `mods/`):
```sh
cd /home/user/wt-s19                                   # HEAD = 6a331cb
cargo build -q --release -p frontline-cli
S="skirmish --ai-vs-ai --seed 1 --seeds 20 --both-bases --summary --minutes 45"
tools/batch.sh target/s19/base/skirmish40.json -- $S                       # Kessel Ridge, Germany-USA
tools/batch.sh target/s19/base-lb/skirmish40.json -- $S --map ww2:linden_brook
tools/batch.sh target/s19/base-su/skirmish40.json -- $S --faction0 ww2:germany --faction1 ww2:ussr
```
After each stage X in L, A, B, C (same three commands into `target/s19/X`, `X-lb`, `X-su`):
```sh
cargo build -q --release -p frontline-cli
python3 -I tools/neutral.py target/s19/base target/s19/X        # must print: skirmish40.json: same 40/40
python3 -I tools/neutral.py target/s19/base-lb target/s19/X-lb  # Linden Brook; required after C, optional earlier
python3 -I tools/neutral.py target/s19/base-su target/s19/X-su  # USSR: the only set where rider jobs run; required after C
tools/check.sh quick 6a331cb                                     # fmt, clippy -D warnings, tests of changed crates, owner_sites --check
tools/owner_sites.sh --check
```
The hard gate is Kessel Ridge **same 40/40** at every stage. The two other sets are named `skirmish40.json` in their own directories
on purpose: `neutral.py` ignores `hash` only in files of that name. Between stages the orchestrator runs `tools/check.sh tests`, and
`tools/verify.sh` before the push. A stage that is not 40/40 bisects by reverting its files one at a time; it never "fixes" a default.
**Done when:** the three sets are equal after C; `grep -nE 'const [A-Z_0-9]+_(M|S|MM|DM|PCT|X|TICKS|N): ' crates/sim/src/ai.rs
crates/sim/src/ai/*.rs` prints only the four report windows of 2.3; `frontline-cli validate mods/ww2` passes; tests of section 7 pass.

## 6. Stages (one sitting each; A, B and C own disjoint files and run in this order)
- **L, layout (content only; Opus).** Owns: `sdk/crates/content/src/tuning.rs`; `mods/ww2/defs/rules/skirmish.toml` (87 commented
  lines under `[ai.armour]` :980, `[ai.mortar]` :1234, `[ai.supply]` :1357, `[ai.transport]` :1377, `[ai.recon]` :1400, `[ai.truck]`
  :1409, `[ai.guns]` :1426, `[ai.fort]` :1462, `[ai.obstacles]` :1509, `[ai.arty]` :1569, `[ai.medic]` :1781, `[ai.flame]` :1911,
  `[ai.riders]` :1958); `sdk/crates/content/tests/` (`resolved_defs.rs`, the snapshot, new `s19_content.rs`, and the key counts in
  `s10a_ai_content.rs:47,51` 42 -> 60, `s10b_ai_content.rs:82,87` 52 -> 75, `s11a1_content.rs:86,90` and `s11a2_content.rs:66` 34 ->
  36, `s12_content.rs:68` 9 -> 13); `crates/sim/src/world.rs` (SAVE 36, the history line, and three `#[cfg(test)] mod` lines beside
  `mod b3_tests;` :3114); three stub files `crates/sim/src/s19_works_tests.rs`, `s19_vehicles_tests.rs`, `s19_fire_tests.rs` (a module
  comment only); `docs/modding/tuning.md` (section 8). Plays the base sets first. One commit: "S19 L: 87 AI keys in the setup (SAVE 36)".
- **Build A, works and obstacles (41 keys).** Owns: `crates/sim/src/ai/fort.rs`, `ai/breach.rs`, `ai/obstacles.rs`, `ai/sweep.rs`,
  `ai/demolish.rs`, `crates/sim/src/s19_works_tests.rs`; may edit comments in `s10a_ai_tests.rs:2933`, `s10c_ai_front_tests.rs:1969`.
  One exception to file ownership: `REFUSAL_KEEP_MIN_S` (`obstacles.rs:34`, read at `fort.rs:428`) is re-exported at `ai.rs:225`;
  A deletes that one name from the `pub use` list there and touches nothing else in `ai.rs`.
- **Build B, vehicles, core and mortar (29 keys).** Owns: `crates/sim/src/ai.rs` (`ENEMY_EYE_MM` :1209, used by `guns.rs:646,1016,1309`,
  `overwatch.rs:442`, `transport.rs:790`, `truck.rs:791`; the `STILL_TICKS` read at :1700; A already cleaned :225), `ai/armour.rs`,
  `ai/overwatch.rs`, `ai/guns.rs` (its test module too: :1309, :1366 use the eye heights; take them from `tuning()` :1256),
  `ai/transport.rs`, `ai/truck.rs`, `ai/mortar.rs`, `sdk/crates/cli/src/gun_trace.rs`, `crates/sim/src/s19_vehicles_tests.rs`.
- **Build C, fire and men (17 keys).** Owns: `crates/sim/src/ai/arty.rs`, `ai/flame.rs`, `ai/medic.rs`, `ai/riders.rs`, `ai/supply.rs`,
  `crates/sim/src/s12_ai_tests.rs` (:565, :851 read `ai::medic::STALL_S`; read the setup's `stall_s`), `s19_fire_tests.rs`.
- **Every Build stage:** replace per file, never by a repo-wide rename (`ARRIVE_M` exists in three files, `STALL_X`, `STALL_SLACK_S`,
  `RING_M`, `STAGE_ARRIVE_M` in two each, with different keys); delete the constant; keep its comment's meaning in the key's doc (L wrote
  it); update doc links `[`X`]` to the key name; run section 5; if `owner_sites.sh --check` reports a moved line, fix its row in
  `docs/slices/S17-sites.md` in the same commit (sequential stages, so no collision); commit only owned files, never `git add -A`.
- **Review** (gate fires: `crates/sim/src/` and SAVE; Opus): reads the diff against 2.1 row by row (value, unit, cast, range), the
  cross checks, the three neutral lines. **Fix**, then **Docs** (Haiku: `S19-log.md`, STATE.md, TODO.md). No Tune stage.

## 7. Tests (few, not 87)
1. `sdk/crates/content/tests/s19_content.rs`, **one table of 87 rows** `(table, key, default, lo, hi)` copied from 2.1: (a) each row is
   in `TABLES` with that range; (b) the shipped mod's value, the table's `Default` (where it has one) and the value resolved from the
   frozen `ww2_s3c` rules (keys absent) all equal `default`; (c) `lo - 1` is refused naming the key where `lo > 0`; (d) the three cross
   checks are refused naming the key; (e) the 13 `KEYS` lengths of 2.2.
2. Already there, now covering the 87: `overrides.rs:155` `every_tuning_key_is_in_the_mod_checked_and_reaches_the_setup` (each key is
   in the mod, `hi + 1` is refused naming it, a value one away changes the setup bytes).
3. Sim, two per Build stage, each "default = old behaviour, changed key = the wanted change", on existing scaffolds:
   A: `work_refused_s` 300 -> 60 retries a refused work after 60 s (scaffold `s10a_ai_tests.rs:2933`); `sweep_strong_pct` 60 -> 100
   ends a sweep job of an 80 % squad. B: `min_bombs` 2 -> 5 makes a mortar squad with 3 bombs order nothing; `pit_half_m` 2 -> 4
   doubles the pit line the gun job orders. C: `ai.medic.stall_s` 120 -> 60 drops a stalled walk at 60 s (scaffold
   `s12_ai_tests.rs:531`); `fo_clear_m` 80 -> 0 keeps a post with an enemy at 50 m (scaffold `s11a1_ai_tests.rs:726`).
4. One save test in `s19_works_tests.rs`: a setup with one S19 key changed saves, loads and keeps its hash; a setup with the key out
   of range fails `validate()` (pattern `b3_tests.rs:92-123`).

## 8. Docs
- `docs/modding/tuning.md` (stage L): one row after the S15-ai row (:99), "S19 AI fine keys", listing per table every key with range
  and default, the three cross checks, and "defaults are the former constants; ranges are load guards, not advice". The line "Engine
  limits ... stay in code" (:119) gains a pointer to section 2.3 of this file.
- `docs/STATE.md` (Docs stage): "Versions" gets `S19 36/18`; a short "S19" section (87 keys, neutral 40/40 on three sets, what stays
  constant, S19b); the index row. `docs/TODO.md`: S19-1..8 "(A) assumed", S19b in the queue. `docs/slices/S19-log.md` (at most 150 lines).
  `docs/modding/autotune.md`: one sentence that the keys of 2.1 are ordinary knobs.

## 9. Risks
1. **Not neutral by a slip** (wrong key at a site, a cast, `<` vs `<=` copied wrong): the 40/40 gate per stage on Kessel Ridge, plus
   Linden Brook and the USSR set at the end; rider keys (`ai.riders`) are only exercised by the USSR set, flame and medic keys by all.
2. **Same-named constants** in different files (stage rule in 6). 3. **`ai.rs` shared**: Build B owns it (`:1209`, `:1700`); A edits `:225` only.
4. **`owner_sites.sh --check`** matches line text: an edited line that also holds an owner comparison needs its `S17-sites.md` row.
5. **Old saves** of version 35 are refused (expected). 6. **S20 runs in parallel** (`/home/user/wt-s20`): if it also bumps SAVE or adds
   keys, the second to merge takes the next number, merges the `world.rs` history line and re-blesses BASELINE and the snapshot.
7. **Ranges are guards, not safe values**: `stage_arrive_m` 1 is legal and can stall a job on its `*_max_s`; liveness limits stay keys.
8. **20 Hz**: `still_ms` is 60 ticks at 20 Hz where the constant was 90; `TICK_HZ_ALLOWED` is `[30, 20]` (`scenario.rs:31`), the mod is
   30 Hz (`skirmish.toml:4`) and no shipped rules file with an AI is 20 Hz (S19-4).
9. **Cost**: a field read replaces a constant; the setup grows by about 100 bytes. No tick risk. 10. **Size of `tuning.rs`** (4235
   lines, about +450): L is the longest sitting; if it runs long it stops once the commit is neutral and hands test 7.1 to Build A.

## 10. Owner questions (the work proceeds on each (A); Eva may reopen any)
- **S19-1 Scope.** (A) The 87 named scalar constants now; inline literals as S19b after a naming pass. (B) Inline literals in the same
  slice (about +70 keys, each needs a meaning first; not a mechanical move).
- **S19-2 Where the keys live.** (A) In the existing `[ai.<area>]` tables, restated with comments in the shipped `skirmish.toml`.
  (B) New `[ai.<area>.fine]` sub-tables. (C) Defaults only, absent from the shipped file (fewer lines, but a modder cannot see them).
- **S19-3 Report windows** (`OVERDUE_S` 900, `OVERDUE_BARRIER_S` 1200, `REORDER_WINDOW_S` 300, `MEAS_TIMEOUT_S` 600). (A) Stay
  constants: they define counters that old targets read. (B) Keys.
- **S19-4 `STILL_TICKS`.** (A) `ai.mortar.still_ms` 3000, converted by the tick rate (the same 90 ticks at 30 Hz; a 20 Hz rules file,
  none shipped, gets the documented 3 s instead of 4.5 s). (B) Leave it a constant.
- **S19-5 Per-plan budgets** (`PLAN_RAYS` 48, `MODE_CHECKS` 3, `SPOT_TRIES` 8, `PROBE_MEN` 8, `FO_CANDIDATES` 15, `SHELTER_SPOTS` 8).
  (A) Stay in code (tick p99 guards; the S3b rule). (B) Keys with tight ranges.
- **S19-6 Versions.** (A) SAVE 36 in the layout commit, PROTOCOL 18 kept (S13 and B3 precedent). (B) Also PROTOCOL 19.
- **S19-7 Lengths tied to a def's geometry** (`gun_wall_len_m` 4 = two 2 m sandbag segments, `pit_half_m` 2, `shelter_step_mm` 250,
  `front_laid_m` 1). (A) Keys with the narrow ranges of 2.1. (B) Constants until the fort defs carry these lengths themselves.
- **S19-8 Geometry tables** (`AHEAD_M`, `POST_STEPS`, mortar `SPOTS`). (A) Constants; S19b may add an array form. (B) Numbered keys now.
