//! S19 (docs/slices/S19-ai-tunables.md 2.1, 7.1): the 87 AI fine keys,
//! former sim constants, in their `[ai.*]` tables. One table of 87 rows
//! `(table, key, default, lo, hi)` copied from spec 2.1: (a) each row is in
//! `TABLES` with that range; (b) the shipped mod, the table's `Default` (or
//! `AiMortarTuning::legacy`) and the frozen `ww2_s3c` rules (keys absent)
//! all give `default`; (c) `lo - 1` is refused naming the key where
//! `lo > 0`; (d) the three cross checks are refused naming the key, on load
//! and on the setup; (e) the 13 `KEYS` lengths of spec 2.2.

use std::path::{Path, PathBuf};

use frontline_content::tuning::{
    AiArmourTuning, AiArtyTuning, AiFlameTuning, AiFortTuning, AiGunsTuning, AiMedicTuning,
    AiMortarTuning, AiObstacleTuning, AiReconTuning, AiRidersTuning, AiSupplyTuning,
    AiTransportTuning, AiTruckTuning, TABLES,
};
use frontline_content::{Difficulty, MatchRequest, ModDefs};
use serde_json::Value;

/// Spec 2.1, row by row: `(table, key, default, lo, hi)`.
const ROWS: [(&str, &str, u32, u32, u32); 87] = [
    // Group A: works and obstacles.
    ("fort", "load_tries", 2, 0, 8),
    ("fort", "site_near_m", 6, 0, 100),
    ("fort", "facing_m", 10, 1, 500),
    ("fort", "gun_wall_len_m", 4, 1, 100),
    ("fort", "wire_retry_m", 25, 0, 500),
    ("fort", "run_drive_s", 180, 0, 3600),
    ("fort", "work_refused_s", 300, 0, 3600),
    ("fort", "dugouts_max", 2, 0, 8),
    ("fort", "watch_stall_x", 3, 1, 20),
    ("fort", "watch_slack_s", 60, 0, 3600),
    ("fort", "watch_near_m", 12, 0, 2000),
    ("fort", "shelter_step_mm", 250, 50, 5000),
    ("fort", "wire_eye_mm", 1500, 0, 3000),
    ("fort", "wire_mark_mm", 500, 0, 3000),
    ("fort", "stage_arrive_m", 10, 1, 100),
    ("fort", "smoke_slack_m", 3, 0, 100),
    ("fort", "smoke_arrive_m", 3, 1, 100),
    ("fort", "charge_near_m", 6, 0, 100),
    ("obstacles", "barrier_len_m", 20, 1, 500),
    ("obstacles", "bunker_near_m", 40, 0, 2000),
    ("obstacles", "own_blocked_m", 8, 0, 100),
    ("obstacles", "site_taken_m", 2, 0, 100),
    ("obstacles", "front_at_site_m", 20, 0, 2000),
    ("obstacles", "front_laid_m", 1, 0, 100),
    ("obstacles", "refused_keep_min_s", 300, 0, 3600),
    ("obstacles", "sweep_short_m", 10, 0, 500),
    ("obstacles", "sweep_hold_m", 10, 0, 500),
    ("obstacles", "sweep_arrive_m", 8, 1, 100),
    ("obstacles", "sweep_strong_pct", 60, 0, 100),
    ("obstacles", "file_past_m", 5, 0, 100),
    ("obstacles", "file_done_m", 2, 0, 100),
    ("obstacles", "file_gap_m", 3, 1, 100),
    ("obstacles", "file_near_m", 30, 0, 2000),
    ("obstacles", "file_in_m", 2, 0, 100),
    ("obstacles", "sweep_stall_x", 3, 1, 20),
    ("obstacles", "sweep_stall_slack_s", 60, 0, 3600),
    ("obstacles", "demolish_stand_m", 4, 0, 100),
    ("obstacles", "demolish_arrive_m", 8, 1, 100),
    ("obstacles", "demolish_there_m", 10, 1, 100),
    ("obstacles", "demolish_stall_x", 3, 1, 20),
    ("obstacles", "demolish_stall_slack_s", 60, 0, 3600),
    // Group B: vehicles, core and mortar.
    ("armour", "enemy_eye_mm", 1500, 0, 3000),
    ("armour", "crew_wait_m", 30, 0, 2000),
    ("armour", "open_top_backoff_m", 40, 0, 2000),
    ("armour", "overwatch_at_spot_m", 6, 1, 100),
    ("armour", "overwatch_on_track_m", 5, 0, 100),
    ("armour", "overwatch_give_up_s", 20, 0, 3600),
    ("armour", "enemy_side_m", 150, 0, 2000),
    ("recon", "backoff_gap_s", 10, 0, 3600),
    ("recon", "clear_slack_m", 12, 0, 2000),
    ("recon", "clear_step_m", 20, 1, 500),
    ("recon", "clear_steps", 16, 1, 64),
    ("guns", "eye_mm", 1200, 0, 3000),
    ("guns", "low_eye_mm", 450, 0, 3000),
    ("guns", "back_off_m", 60, 0, 2000),
    ("guns", "recrew_clear_m", 40, 0, 2000),
    ("guns", "pit_half_m", 2, 1, 20),
    ("transport", "meet_repath_m", 25, 0, 2000),
    ("transport", "rider_eye_mm", 1800, 0, 3000),
    ("truck", "settle_m", 40, 0, 2000),
    ("truck", "ring_m", 25, 0, 500),
    ("truck", "ring_n", 8, 1, 32),
    ("truck", "flee_step_m", 60, 1, 2000),
    ("truck", "crate_near_m", 12, 0, 2000),
    ("truck", "job_max_s", 180, 1, 3600),
    ("truck", "eye_mm", 2000, 0, 5000),
    ("mortar", "min_bombs", 2, 1, 50),
    ("mortar", "spot_clear_m", 50, 0, 2000),
    ("mortar", "still_ms", 3000, 0, 60000),
    ("mortar", "spot_arrived_m", 5, 1, 100),
    // Group C: fire and men.
    ("arty", "fo_clear_m", 80, 0, 2000),
    ("arty", "fo_arrived_m", 10, 1, 100),
    ("flame", "target_clear_m", 6, 0, 1000),
    ("flame", "bunker_manned_m", 4, 0, 1000),
    ("flame", "failed_near_m", 8, 0, 1000),
    ("flame", "stage_arrive_m", 6, 1, 100),
    ("flame", "stand_arrive_m", 3, 1, 100),
    ("flame", "same_spot_m", 2, 0, 100),
    ("flame", "walk_progress_dm", 10, 0, 1000),
    ("medic", "stall_s", 120, 1, 3600),
    ("medic", "carry_clear_m", 30, 0, 2000),
    ("medic", "field_reach_m", 100, 0, 2000),
    ("medic", "follow_slack_m", 20, 0, 2000),
    ("riders", "arrive_m", 20, 1, 1000),
    ("riders", "drop_wait_s", 5, 0, 3600),
    ("supply", "hq_ring_m", 20, 0, 500),
    ("supply", "tank_side_m", 4, 0, 100),
];

fn ww2() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mods/ww2")
}

/// The S3c content frozen before S4 (`fixtures/ww2_s3c`): a rules file
/// with none of the S19 keys.
fn s3c() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ww2_s3c")
}

fn load(root: &Path) -> ModDefs {
    ModDefs::load(root).unwrap_or_else(|e| panic!("{e}"))
}

fn req() -> MatchRequest {
    MatchRequest::skirmish(1, "ww2:germany", "ww2:usa", Difficulty::Normal)
}

fn write(name: &str, text: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("frontline-s19-{name}-{}.toml", std::process::id()));
    std::fs::write(&p, text).unwrap();
    p
}

/// The error text of an override that must be refused.
fn refused(defs: &ModDefs, name: &str, text: &str) -> String {
    let f = write(name, text);
    let e = defs
        .clone()
        .apply_override(&f, "ww2:skirmish")
        .expect_err(text)
        .to_string();
    let _ = std::fs::remove_file(&f);
    e
}

/// The resolved `[ai]` tables of a setup, as JSON (table -> key -> value).
fn ai_json(defs: &ModDefs) -> Value {
    let s = defs.resolve(&req()).unwrap_or_else(|e| panic!("{e}"));
    serde_json::to_value(&s.rules.ai).unwrap()
}

/// A table's `Default` (or the mortar's `legacy`) as JSON; `[ai.armour]`
/// has none (the rules must state the table).
fn default_json(table: &str) -> Option<Value> {
    let v = match table {
        "fort" => serde_json::to_value(AiFortTuning::default()),
        "obstacles" => serde_json::to_value(AiObstacleTuning::default()),
        "recon" => serde_json::to_value(AiReconTuning::default()),
        "guns" => serde_json::to_value(AiGunsTuning::default()),
        "transport" => serde_json::to_value(AiTransportTuning::default()),
        "truck" => serde_json::to_value(AiTruckTuning::default()),
        "mortar" => serde_json::to_value(AiMortarTuning::legacy(6)),
        "arty" => serde_json::to_value(AiArtyTuning::default()),
        "flame" => serde_json::to_value(AiFlameTuning::default()),
        "medic" => serde_json::to_value(AiMedicTuning::default()),
        "riders" => serde_json::to_value(AiRidersTuning::default()),
        "supply" => serde_json::to_value(AiSupplyTuning::default()),
        "armour" => return None,
        t => panic!("no table {t}"),
    };
    Some(v.unwrap())
}

/// Control: change one row's range or default (or one key's range or
/// default in `tuning.rs`, or its value in the mod) and (a) or (b) fails.
#[test]
fn the_87_keys_have_their_ranges_and_defaults_everywhere() {
    let ww2 = ai_json(&load(&ww2()));
    let old = ai_json(&load(&s3c()));
    let mut seen = std::collections::BTreeSet::new();
    for (table, key, default, lo, hi) in ROWS {
        assert!(seen.insert((table, key)), "row ai.{table}.{key} twice");
        // (a) In `TABLES` with the spec's range.
        let path = format!("ai.{table}");
        let keys = TABLES
            .iter()
            .find(|(t, _)| *t == path)
            .unwrap_or_else(|| panic!("no table {path}"))
            .1;
        let (_, klo, khi) = keys
            .iter()
            .find(|(k, _, _)| *k == key)
            .unwrap_or_else(|| panic!("{path}.{key} not in TABLES"));
        assert_eq!((*klo, *khi), (lo, hi), "{path}.{key} range");
        assert!((lo..=hi).contains(&default), "{path}.{key} default");
        // (b) The shipped mod, the frozen S3c rules (key absent: the serde
        // default) and the table's `Default` give today's constant.
        assert_eq!(ww2[table][key], default, "{path}.{key} in mods/ww2");
        assert_eq!(old[table][key], default, "{path}.{key} absent (ww2_s3c)");
        if let Some(d) = default_json(table) {
            assert_eq!(d[key], default, "{path}.{key} in Default");
        }
    }
    assert_eq!(seen.len(), 87);
}

/// (c) One under the lower bound is refused naming the key (where the
/// bound is above 0). Control: widen one range to `0..=hi` in `tuning.rs`
/// and its case is accepted.
#[test]
fn one_under_the_lower_bound_is_refused_naming_the_key() {
    let defs = load(&ww2());
    let mut n = 0;
    for (table, key, _, lo, _) in ROWS.iter().filter(|r| r.3 > 0) {
        let e = refused(&defs, "lo", &format!("[ai.{table}]\n{key} = {}\n", lo - 1));
        assert!(
            e.contains(&format!("ai.{table}.{key}")),
            "ai.{table}.{key}: {e}"
        );
        n += 1;
    }
    assert_eq!(n, 27);
}

/// (d) The three cross checks, on load and on the setup (saves are
/// untrusted). Control: drop one check from `tuning.rs` and its case is
/// accepted.
#[test]
fn the_three_cross_checks_are_refused_naming_the_key() {
    let defs = load(&ww2());
    for (text, path) in [
        // The low (hull-down) line above the gun's eye line.
        ("[ai.guns]\nlow_eye_mm = 1201\n", "ai.guns.low_eye_mm"),
        // Counted as past the lane end farther out than the walk goes.
        (
            "[ai.obstacles]\nfile_done_m = 6\n",
            "ai.obstacles.file_done_m",
        ),
        // A recon car stopped at its cleared spot still in reach.
        ("[ai.recon]\nclear_slack_m = 6\n", "ai.recon.clear_slack_m"),
        (
            "[ai.armour]\noverwatch_at_spot_m = 12\n",
            "ai.recon.clear_slack_m",
        ),
    ] {
        let e = refused(&defs, "cross", text);
        assert!(e.contains(path), "{text}: {e}");
    }
    // At the limit each is accepted.
    for text in [
        "[ai.guns]\nlow_eye_mm = 1200\n",
        "[ai.obstacles]\nfile_done_m = 5\n",
        "[ai.recon]\nclear_slack_m = 7\n",
    ] {
        let f = write("edge", text);
        defs.clone()
            .apply_override(&f, "ww2:skirmish")
            .unwrap_or_else(|e| panic!("{text}: {e}"));
        let _ = std::fs::remove_file(&f);
    }
    let paths = |s: &frontline_content::MatchSetup| -> Vec<String> {
        s.validate().iter().map(|i| i.path.clone()).collect()
    };
    let s0 = defs.resolve(&req()).unwrap();
    assert!(s0.validate().is_empty());
    let mut s = s0.clone();
    s.rules.ai.guns.low_eye_mm = s.rules.ai.guns.eye_mm + 1;
    assert_eq!(paths(&s), ["rules.ai.guns.low_eye_mm"]);
    let mut s = s0.clone();
    s.rules.ai.obstacles.file_done_m = s.rules.ai.obstacles.file_past_m + 1;
    assert_eq!(paths(&s), ["rules.ai.obstacles.file_done_m"]);
    let mut s = s0.clone();
    s.rules.ai.recon.clear_slack_m = s.rules.ai.armour.overwatch_at_spot_m;
    assert_eq!(paths(&s), ["rules.ai.recon.clear_slack_m"]);
}

/// (e) The key counts of spec 2.2 (old + S19). Control: add or drop a key
/// in one table and its count fails.
#[test]
fn the_13_tables_have_their_key_counts() {
    let counts = [
        ("fort", AiFortTuning::KEYS.len(), 60),
        ("obstacles", AiObstacleTuning::KEYS.len(), 75),
        ("armour", AiArmourTuning::KEYS.len(), 40),
        ("recon", AiReconTuning::KEYS.len(), 10),
        ("guns", AiGunsTuning::KEYS.len(), 37),
        ("transport", AiTransportTuning::KEYS.len(), 21),
        ("truck", AiTruckTuning::KEYS.len(), 21),
        ("mortar", AiMortarTuning::KEYS.len(), 11),
        ("arty", AiArtyTuning::KEYS.len(), 36),
        ("flame", AiFlameTuning::KEYS.len(), 24),
        ("medic", AiMedicTuning::KEYS.len(), 13),
        ("riders", AiRidersTuning::KEYS.len(), 8),
        ("supply", AiSupplyTuning::KEYS.len(), 11),
    ];
    for (table, got, want) in counts {
        assert_eq!(got, want, "ai.{table}");
        let n = ROWS.iter().filter(|r| r.0 == table).count();
        assert!(n <= got, "ai.{table}: {n} S19 rows");
    }
    assert_eq!(ROWS.len(), 87);
}
