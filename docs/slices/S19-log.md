# S19 log (AI tunables into TOML; at most 150 lines)
Spec: `docs/slices/S19-ai-tunables.md`. Branch `s19-build` (local, not pushed), base `<BASE>` = `6a331cb` (main with PR 13;
SAVE 35, PROTOCOL 18). Commits: `9707f6c` plan, `9d90965` stage L, `1d4bcb6` A, `53a1b4f` B, `10994a5` C. Both S19 and S20 are merged
on `claude/project-thread-crtlhw` (HEAD `8f462ba` before this docs commit). Commit only your files, never `git add -A`, never `target/`, `.claude/`.

## For the next stage (rewritten by every stage; at most 30 lines)
**State: S19 built, reviewed (no behaviour finding), documented.** Next: the owner's merge OK, then the PR to main. No Fix, no Tune
(owner rule 2026-11-25: no balance runs; no default changed).
**Versions:** SAVE **36**, PROTOCOL **18** (no wire change; `sdk/docs/net/relay-protocol.md` has the note).
**Neutral:** Kessel Ridge, Linden Brook and Germany-USSR 40 sets each **same 40/40** against `6a331cb` after every stage L, A, B, C
(`tools/neutral.py` ignores the `hash` field, which changes because the setup bytes are hashed).
**Known gap, said plainly:** the three 40-sets do not exercise some read sites (breach staging and smoke keys, demolition keys,
bunker keys, `supply.tank_side_m`; `fort.barrier_len_m` and `wire_retry_m` barely; rider keys only in the USSR set). Those were
checked by reading every site line by line and by the existing unit tests, not by a match.
**Follow-ups** (in `docs/TODO.md`): S19b (name and move the about 70 inline literals, spec 2.4); `gun_trace.rs` target eye;
owner questions S19-1..8 run on (A).
**Merging with S20:** S19 changed no `combat.rs`, `vehicle.rs`, `tools/` or `S17-sites.md` line; the two slices touch different files.

## What was built
- **Keys.** 87 named AI constants (of 164 in `crates/sim/src/ai.rs` and `ai/*.rs`) became `u32` keys of existing `[ai.*]` tables
  (`tuning_table!`, `sdk/crates/content/src/tuning.rs`): `ai.fort` +18, `ai.obstacles` +23, `ai.armour` +7, `ai.recon` +4,
  `ai.guns` +5, `ai.transport` +2, `ai.truck` +7, `ai.mortar` +4, `ai.arty` +2, `ai.flame` +7, `ai.medic` +4, `ai.riders` +2,
  `ai.supply` +2. No new struct, table or plumbing: the keys reach `frontline-cli validate`, the schema, `-o` files,
  `--rules-override`, `--ab`, `tools/ablate.sh` and `tools/autotune` by their dotted path.
- **Defaults and ranges.** Each key has a range check at load and on a save, one `d_s19_<table>_<key>` default equal to the former
  constant (serde default; a rules file without the key, such as the frozen `ww2_s3c`, loads today's value) and a restating line in
  `mods/ww2/defs/rules/skirmish.toml`. The 87 constants are deleted; the sim reads `g.setup.rules.ai.<table>.<key>` at the point of
  use (a free function with no setup gets the table or the value as a parameter). `docs/modding/tuning.md` has the key rows.
- **Cross checks** (refused at load, naming the key): `ai.guns.low_eye_mm <= eye_mm`; `ai.obstacles.file_done_m <= file_past_m`;
  `ai.recon.clear_slack_m > ai.armour.overwatch_at_spot_m`.
- **`STILL_TICKS` 90 became `ai.mortar.still_ms` 3000**, converted by the tick rate: 90 ticks at the mod's 30 Hz; a 20 Hz rules
  file gets 60 ticks (3 s, not 4.5 s). No shipped rules file with an AI runs 20 Hz (S19-4 (A)).
- **What stays constant (77).** Caps of saved arrays and bounds on an untrusted save, enum indices, name tables, geometry tables
  (`AHEAD_M`, `POST_STEPS`, `SPOTS`), per-plan cost budgets (`PLAN_RAYS`, `MODE_CHECKS`, `SPOT_TRIES`, `PROBE_MEN`, `FO_CANDIDATES`,
  `SHELTER_SPOTS`) and four report windows (`REORDER_WINDOW_S`, `OVERDUE_S`, `OVERDUE_BARRIER_S`, `MEAS_TIMEOUT_S`). Spec 2.3 lists
  each. The inline literals (about 70) are S19b.
- **Versions.** SAVE 35 -> 36 in the layout commit L (the new setup fields change the saved bytes; history line in `world.rs`; no state
  field). PROTOCOL stays 18 (S13 and B3 precedent; a differing build is already refused by `build_id` and the `Ready` setup hash).
  BASELINE in `sdk/crates/content/tests/resolved_defs.rs` and `snapshots/ww2_canonical.json` re-blessed in L; the save fuzz mirror is 36.
- **Stages.** L (content only: `tuning.rs`, `skirmish.toml`, content tests, `world.rs` version, three empty sim test stubs), A (works
  and obstacles, 41 keys), B (vehicles, core and mortar, 29 keys), C (fire and men, 17 keys). Stage rule: replace per file, never by a
  repo-wide rename (`ARRIVE_M` is in three files, `STALL_X`, `STALL_SLACK_S`, `RING_M`, `STAGE_ARRIVE_M` in two each).

## Checks (breakage and neutrality only; no balance runs)
- **Neutral:** the three sets above, `same 40/40` after L, A, B and C (Kessel Ridge, Linden Brook, Germany-USSR; USSR is the only set
  where rider jobs run).
- **Content tests** `sdk/crates/content/tests/s19_content.rs` (4 tests, one 87-row table `(table, key, default, lo, hi)`): every row is
  in `TABLES` with its range; the shipped value, the table's `Default` and the value resolved from `ww2_s3c` all equal the default;
  `lo - 1` is refused naming the key; the three cross checks are refused naming the key; the 13 `KEYS` lengths. The existing
  `overrides.rs` test `every_tuning_key_is_in_the_mod_checked_and_reaches_the_setup` now covers the 87 as well. Key counts in
  `s10a_ai_content.rs`, `s10b_ai_content.rs`, `s11a1_content.rs`, `s11a2_content.rs`, `s12_content.rs` updated.
- **Sim tests** (`crates/sim/src/s19_works_tests.rs`, `s19_vehicles_tests.rs`, `s19_fire_tests.rs`): 7 behaviour tests on 7 keys
  (`work_refused_s`, `sweep_strong_pct`, `min_bombs`, `pit_half_m`, `still_ms`, `medic.stall_s`, `fo_clear_m`: default is the old
  behaviour, a changed key gives the wanted change) plus 1 save and validate test (a setup with one S19 key changed saves, loads and keeps
  its hash; one out of range fails `validate()`). Each behaviour test was proven to fail when its read is reverted.

## Deviations from the plan
- The sweep test uses an 87 % squad: the plan's 80 % cannot be reached with 8 men (shares come in steps of 12.5 %).
- The `corridor()` test helper in `ai/guns.rs` uses a literal 1500 mm eye height: `[ai.armour]` has no `Default` to read it from.
- `gun_trace.rs` reads `ai.guns.eye_mm` for the gun end of its sight line (plan 3), but its target end keeps `TARGET_EYE_MM` 1500
  as a constant: it does not follow `ai.armour.enemy_eye_mm` (open item).
- Nothing else differs from the plan: no value changed, no default changed.

## Unfinished
- **S19b:** name the about 70 inline literals in AI code (48 `Fx::from_int` / `from_milli` / `from_ratio` lines, 22 literal radii in
  `within_m` / `sq_m`, about 94 lines of integer arithmetic with a literal, most of them unit conversions), then move them by this
  method.
- `gun_trace.rs` target eye (above).
- The per-key proof for the read sites the 40-sets do not exercise rests on reading and unit tests (known gap above).

## Review (independent, `crates/sim/src/` and SAVE gate)
No behaviour finding. Checked: every one of the 87 values re-audited by script (old constant = default = shipped TOML line, and the
range contains the default); all read sites read for a wrong key or a changed operator (`<` against `<=`, a cast, a unit): none; the
three cross checks; the three neutral sets after each stage. The known gap above stands (spec 9, risk 1).
