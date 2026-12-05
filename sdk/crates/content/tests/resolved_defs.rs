//! S4 Part A migration guards (docs/slices/S4-variants.md, "Migration plan").
//!
//! * `setup_bytes_baseline`: the `MatchSetup` the shipped `ww2` mod resolves
//!   to is byte-identical to the one recorded before the variant system
//!   (`63c3e36`): its postcard bytes are part of the state hash, so equal
//!   bytes here plus equal match hashes prove Part A changed no behaviour.
//! * `legacy_view_matches_snapshot`: every resolved def of `mods/ww2`, as
//!   JSON, still carries every key and value the old loader produced
//!   (`snapshots/ww2_resolved.json`, written by the old loader; never
//!   re-blessed in S4).
//! * `canonical_view_matches_snapshot`: the full resolved view (members,
//!   tags, capabilities, card keys) equals
//!   `snapshots/ww2_canonical.json`. Content changes update it on purpose:
//!   `BLESS=1 cargo test -p frontline-content --test resolved_defs`.

use std::path::{Path, PathBuf};

use frontline_content::{Difficulty, MatchRequest, MatchSetup, ModDefs, PlayerRequest};
use serde_json::Value;

fn ww2_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../mods/ww2")
}

/// The S3c content frozen before the S4 content switch (`fixtures/
/// ww2_s3c/README.md`): the legacy unit files the legacy guards load.
fn s3c_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ww2_s3c")
}

fn snapshots() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots")
}

/// The frozen S3c content (legacy guards).
fn load() -> ModDefs {
    ModDefs::load(&s3c_root()).unwrap_or_else(|e| panic!("{e}"))
}

/// The live `mods/ww2` (the canonical view).
fn live() -> ModDefs {
    ModDefs::load(&ww2_root()).unwrap_or_else(|e| panic!("{e}"))
}

fn ai_vs_ai(rules: &str, a: &str, b: &str, seed: u64, difficulty: Difficulty) -> MatchRequest {
    MatchRequest {
        rules: rules.into(),
        map: "ww2:kessel_ridge".into(),
        seed,
        players: vec![
            PlayerRequest {
                faction: a.into(),
                ai: true,
                difficulty,
                team: None,
            },
            PlayerRequest {
                faction: b.into(),
                ai: true,
                difficulty,
                team: None,
            },
        ],
    }
}

fn setup_hash(s: &MatchSetup) -> u64 {
    let bytes = postcard::to_allocvec(s).expect("encoding a setup cannot fail");
    xxhash_rust::xxh3::xxh3_64(&bytes)
}

/// xxh3 of the setups of the frozen S3c content (`fixtures/ww2_s3c`).
/// S4 Part A kept the `63c3e36` values (0x5871bd969965f5a6,
/// 0x423d6bd094b287d8, 0x8b78652432150cb0, 0x5871bd969965f5a6,
/// 0x59a3d2447901500a, 0x35fe520d10f8ce52); Part B (B1) changed the setup
/// layout on purpose (members, tags, capabilities, training, card limits,
/// the AI mix by tag, the fourth item kind). The S4 Fix stage added one
/// rules field to the setup (`items.crew_pickup_reach_m`, default 30 m,
/// review L5); the Part B values were 0x61dcc7e06ca47ff6,
/// 0xe66560dffba1e680, 0xe1faafbe66546d9f, 0x61dcc7e06ca47ff6,
/// 0x609ba8ba1224583f, 0x672de1cdc6cb85c6. S5a (A2) changed the layout on
/// purpose (cartridges, supply weights, feeds and member rounds, `rare`,
/// `rare_cap` and the rack factor, the `[supply]` and `[combat.share]`
/// rules); the S4 Fix values were 0x10e500c23953fb93, 0x3689d883fe85dd98,
/// 0xe43938148a1d867e, 0x10e500c23953fb93, 0xdc46d00b47f91e5c,
/// 0xb73ebf70d33b818b. S5a Part B changed it again on purpose (the
/// `[combat.fire]` and `[ai.ammo]` rules, the weapon `hold_beyond_pct`);
/// the Part A values were 0x981be222d89dc533, 0xa361b2c3d8ab0501,
/// 0x8c8da20bb09e1c4a, 0x981be222d89dc533, 0xbf2dcec35942ab25,
/// 0x8a441c7150adde30. The S5a Fix added three rules keys
/// (`hold_spring_points`, `ambush_release_m`, `base_bomb_after_fire_s`);
/// the Part B values were 0xc75149efb1159f88, 0xa2342d0679d92657,
/// 0x8fa980212ecdf1f2, 0xc75149efb1159f88, 0xcd0a7c0c5ede5b2a,
/// 0xf7f2ebfeb6842321. S5b (Part A) changed the layout on purpose (the
/// weapon `indirect` table, the `[fire_mission]` rules and `[ai.mortar]`,
/// all absent or legacy defaults in this content); the S5a Fix values were
/// 0xbb3b8dae2e8c822a, 0x69d3ee2a3c5151fe, 0xb46ab44ea1747786,
/// 0xbb3b8dae2e8c822a, 0x46802df03f79e372, 0x3940489958d5181a. S6 changed
/// the layout on purpose (the `stocks` list, the pit profiles in the
/// rules, the S6 `[supply]` keys with their defaults and `[ai.supply]`);
/// the S5b values were 0x41265dc0ea30e6f4, 0x09ac37c094fbee1b,
/// 0x1183b57b79b09e46, 0x41265dc0ea30e6f4, 0x1c4ee9689e2794e7,
/// 0x855841c1470238ab. S6b changed the layout on purpose (`[ai.mortar]
/// map_fire_max_miss_m` and `[ai.supply] mortars_per_bearers`, legacy
/// defaults here); the S6 values were 0xc1ee12e6f518a545,
/// 0xf3b32cf1b0378f38, 0x4488c561880a75ae, 0xc1ee12e6f518a545,
/// 0x816f3f3071c87775, 0x04b382a239e8d0b9, and these are the new ones.
/// The live `mods/ww2` is guarded by the canonical snapshot instead.
// S7 (`docs/slices/S7-casemate-td.md` 2): re-recorded once, the vehicle
// setup's shape changed (armour boxes, seat ids, turret flag, gun arc,
// `[vehicles.gunnery] casemate_margin_deg`);
// the S7 port proof shows the same plates, boxes and match results. Build B
// re-recorded it for the open-top and AI keys (`[vehicles.gunnery]
// open_top_item_*`, `[ai.armour]` overwatch, `[ai.infantry]` throws).
// S8b Build A re-recorded it (wheeled mobility keys, optics and screens,
// the two armoured cars and their guns, `[vehicles.driving]` wheeled keys).
// S8b Fix re-recorded it (`[vehicles.driving]` wheeled_stuck_repaths).
// S9 Build A re-recorded it (`[vehicles.guns]`, crew_model, service slots,
// `[tow]`, the Pak 40 and 57 mm M1 with their ammunition, two components).
// S9 Build B re-recorded it (Pak 38, 3-inch M5, Sd.Kfz. 11, the card tow,
// the gun pit, `[vehicles.guns]` min_men, hold_m, abandon_s, hitch_reach_m).
// S9 Fix re-recorded it (`[ai.guns]` arrive_cover_m, resite_idle_s, resite_max).
// S9b re-recorded it (`[ai.guns]` corridor siting keys, `site_spread_deg` gone).
// S9b Fix re-recorded it (default `site_min_m` 150 and `site_rings` 5: the same rings).
// S10a layout (forts, pits, [fortify], Bangalore, capability bits) changed it;
// the S9b values were 0xd3b9ad98eca65f60, 0xbce818eb2c6f70da,
// 0x35297646d7e6b530, 0xd3b9ad98eca65f60, 0xb23d38c337cb5d20, 0x44ea26e805c4ec44.
// S10a-ai layout (`[ai.fort]` in the setup) changed it; the S10a values were
// 0xa0584615a71b264a, 0x8984ca27a8ea7eb4, 0x2ba46897da09a2dd, 0xa0584615a71b264a,
// 0xc134756107a940f9, 0xdafb30aa4eb8084c. S10a-ai stage D (owner 2026-11-11:
// `[ai.fort]` nest/dugout/roof/sandbags keys, wire 60 m, German engineer
// weights) changed it; the Build A-C values were 0xcf34d01b95342d0f,
// 0x2a1f3cd5c00abbb9, 0xd0129bd32566edf0, 0xcf34d01b95342d0f,
// 0x43883242c0df2a86, 0x2ecb31b5c8f84cfa. S10b layout (mine items, the bunker
// pit, capability bits 12-14, forts' mine_item and blocks_vehicles, twelve
// `[fortify]` keys) changed it; the S10a-ai values were 0x5daa3cfaa0de2a90,
// 0x2737846e6d465dee, 0x1a0b8e95f24eb92a, 0x5daa3cfaa0de2a90,
// 0xdc014f6cd5547137, 0xb8067f406a0d5f0f. S10b-ai layout (`[ai.obstacles]`,
// four `[fortify]` mine path keys, `[ai.truck] refusal_memory`) changed it;
// the S10b values were 0x2f76ef89a48bc163, 0x3b20aa290e6df141,
// 0xc12662df01c3b941, 0x2f76ef89a48bc163, 0x3dc8c506574b5338,
// 0x2cc0548b91bc9dff. S10b-ai Build E (`[ai.obstacles] bunker_assign,
// bunker_truck_first, barrier_job_max_s`) changed it; the Build D values were
// 0xc424340dd0d06dfe, 0xfabe2227cf61fb5b, 0x8878cc5fbd8eb1a7,
// 0xc424340dd0d06dfe, 0x33f42ad7211cedcf, 0x9294ac68191a1fd5. Build E chunk 5
// (`[ai.obstacles] lane_file, at_rows`) changed it; the chunk 1 values were
// 0xed3e344352f5e554, 0xaa4f332cb114ca1f, 0x9577526eb7785017,
// 0xed3e344352f5e554, 0xa23a77af71f9120d, 0x46f180c13093cc93. B1-0
// (`[ai.obstacles] demolish_handover`) changed it; the Build E values were
// 0x0edd3625cbff8850, 0x0e0a12502122989d, 0x771679e82a61e35a,
// 0x0edd3625cbff8850, 0xd98c0abff58b7f89, 0x83e1eae4d9de7cb1. B1-0
// (`[ai.obstacles] bunker_yields`) changed it; the demolish_handover values
// were 0x0dbb2ea64d0f56cd, 0x2e7377f64b709c5b, 0x08cccfc6cd91f66f,
// 0x0dbb2ea64d0f56cd, 0x63b149a1e71e2639, 0xbce2882c973caa06. B1-4
// (`[ai.fort] hold_max`) changed it; the bunker_yields values were
// 0x78ab8e38b1ec8a4e, 0x39f9a099bdbc2d57, 0x0c80ed27e0794560,
// 0x78ab8e38b1ec8a4e, 0xfa771bad0d1d41c0, 0xa8cbb4b522ccd0ad.
// B1-5 (`[ai.fort] build_after_s`, `build_min_squads`) changed it; the
// hold_max values were 0x70fe1d236b6c3536, 0xdb2c08dad1cd5288,
// 0x6bf2340bb8651f64, 0x70fe1d236b6c3536, 0x8a04fcd06bb1a586,
// 0x1a6a1fe9fc9e0b87. S10c-ai Build A (twelve `[ai.obstacles]` keys at
// their off values) changed it; the B1-5 values were 0x3fda6cc1e7f9652d,
// 0x12007755d5f26050, 0x05deb39271659bd5, 0x3fda6cc1e7f9652d,
// 0xfe6544dc30f25cd8, 0x45a2537d719f0f76. S10c-ai Build A chunk 2
// (`front_slots` 1, `front_wire_len_m` 40 -> 20) changed it; the chunk 1
// values were 0x9593ad852cb77c7f, 0xc4ca2fa4e0ae9a91, 0x3d7b158596ff4ef5,
// 0x9593ad852cb77c7f, 0x9fc35b22ef854e62, 0xf8178a4c8cd678c8.
// S10c-ai Build B chunk 2 (`front` 0 -> 1, the new `front_home` 0)
// changed it; the Build A chunk 2 values were 0x8e1ac06d2914f09e,
// 0x3f920dd77be28a04, 0x0eeeb39b82fd2eb3, 0x8e1ac06d2914f09e,
// 0xbd30df1752d8f7db, 0x97b96122cc6d095c.
// S10c-ai fix pass 3 (the new `[ai.obstacles] mine_assign_reach_m` 450)
// changed it; the Build B chunk 2 values were 0xcaa4642889a6f13c,
// 0x13c5225b50488cd8, 0x1a0487ab11070c7c, 0xcaa4642889a6f13c,
// 0x9ed4bb657bfadea6, 0x23d580882bba6d30.
// S11a1 Build A (the `[fire_mission]` gun keys, `[supply] arty_base_rearm`,
// `[ai.arty]`, and `IndirectSetup::{low_angle, range, spread}`) changed
// it; the fix pass 3 values were 0xe3126bd862ff1dca, 0x1aef21fc0c166eb7,
// 0x22d77a202d9da7d1, 0xe3126bd862ff1dca, 0x6fa9aae9eeab9435,
// 0x82578541945f24ad.
// S11a2 Build A (the new `[fire_mission]` friendly-fire and counter-battery
// keys and the four new `[ai.arty]` keys) changed it; the S11a1 values were
// 0xf5b40609e6521881, 0xb898a6ecbbe46227, 0x83a1f236e5b268cb,
// 0xf5b40609e6521881, 0x196c9824ba128d6b, 0xd7d21eb2ceaf5e48.
// S11b Build A (`ItemKind::RifleGrenade`, `ItemSetup::stow_ticks`, the
// three rifle-grenade defs, `[items] rifle_grenades, rifle_grenade_gap_s`
// and eight `[ai.arty]` keys) changed it; the S11a2 values were
// 0x18b7613e8eea3dff, 0xc344d589b3b09caa, 0x4c0df0133ff2fee8,
// 0x18b7613e8eea3dff, 0xf13dccae38cc7eb7, 0xf39a3859d272ee2e.
// S12a Build A (`[wounds]`, `[ai.medic]`, `[supply] aid_max`, every value
// its default) changed it; the S11b values were 0x79ccac510eab09eb,
// 0x73d9a8f0c9a270d1, 0x3f839d99d254334a, 0x79ccac510eab09eb,
// 0x03e74cf024db6338, 0x03f390a41147acdf.
// S12a Build B (the aid post layout: `StockSetup::{beds, staff_min}`,
// `DigProfile::AidPit` and `[dig.profiles.aid_pit]`) changed it; the
// Build A values were 0x2bf48bdb91e667a2, 0xe8c49d61d6601d59,
// 0xc3b4b96edc130ae4, 0x2bf48bdb91e667a2, 0x513d4a1133982eea,
// 0x76eb474b3fe36957.
// S13a Build A (`[armour]`, `[vehicles.gunnery] special_min_pct`, seven
// `[ai.armour]` keys, `AmmoSetup::slope_class`, `SquadSetup::ai_heavy`,
// `VehicleSetup::ai_overwatch`, every value its default) changed it; the
// S12 values were 0x1e1c4d16624e99e9, 0xec12abab6c56918f,
// 0x30c12f259a6ed389, 0x1e1c4d16624e99e9, 0x5c3cd09ad6b98d94,
// 0x9959ee9deb0bb7fd.
// B3 code (`[ai.arty] direct_in_budget`, default 0) changed it; the S13
// values were 0x3c7f492027baa0f3, 0x82dc14c3d6b5a508,
// 0x45645832ee66f654, 0x3c7f492027baa0f3, 0x10c9494db95d1aee,
// 0xc9418ead8da4807e.
// S14a Build A (`[flame]`, `[melee]`, `[clear]`, `[ai.flame]`, every value
// its default, every switch 0) changed it; the B3 values were
// 0xeab40cb2122960c1, 0x2a81f7b3b47897ee, 0xc871cc8b8240ceb5,
// 0xeab40cb2122960c1, 0x4f30ae2d701308a1, 0x2f7da91f46cf2629.
// S14a Build B (`[flame] base_refill_ms`, default 2000) changed it; the
// Build A values were 0x3d6d1c3544726b15, 0xcdb1fa4e5d9561e9,
// 0x3940f6319574da56, 0x3d6d1c3544726b15, 0xa27b97d75d700b55,
// 0x2dd59afea04f2b9d.
// S14a Build C (`WeaponSetup::melee`, the weapons' `[melee]` blocks,
// `[melee] drop_cm` default 0; the switch `[melee] enabled` stays 0)
// changed it; the Build B values were
// 0x6ecc7eeea9c3f6b0, 0xaaec0ee881b5f065, 0x702e969a764a6f12,
// 0x6ecc7eeea9c3f6b0, 0xd61c8badbd467e85, 0x6e581b6585ee642c.
// S15a Build A: the S15 keys ([matchups], [riders], [body_armour],
// [ai.riders], [supply] foreign_ammo, [melee] bayonets) and
// TransportSetup::exposed; no value of an existing key changed.
// S16a Build A (`MapSetup::roads`, `[vehicles.road]`,
// `MobilitySetup::road_speed_pct`) changed it; the B3 code values were
// 0xeab40cb2122960c1, 0x2a81f7b3b47897ee, 0xc871cc8b8240ceb5,
// 0xeab40cb2122960c1, 0x4f30ae2d701308a1, 0x2f7da91f46cf2629.
// S16 review (`[vehicles.road] cap_retry_weight_pct`) changed it; the
// S16a values were 0x4c3937e52dc6d9e0, 0x581ae4dfdf332bd5,
// 0x663b27e422e8b1a2, 0x4c3937e52dc6d9e0, 0xa5335681da2200b6,
// 0xf295242268d1ecfa (S16 review alone: 0xced768f332e161be, 0x86adc6852f82bfd8,
// 0xa01f854cde1766c5, 0xced768f332e161be, 0xf787c39095036c7e, 0x8209d9e66ab83bc3).
// S17a Build A (`PlayerSetup::team`, `[teams]`, `[ai.team]`) and the
// merge with the S16 review changed it; S17a alone: 0xcb9f4e0ca75ca07a,
// 0x849012774e0715c8, 0xbd3132cf10459956, 0xcb9f4e0ca75ca07a,
// 0x443d47b184c840ce, 0x50a82256756d98e6.
// S18 (`[teams] handover`, `handover_pop`, `ping_gap_s`) changed it; the
// S17 values were 0xf98a18730dcc69d8, 0x9adcb3c9bfc13124,
// 0xa92afd3f29f2782e, 0xf98a18730dcc69d8, 0x19026291de206f2e,
// 0xf7d2ea888b7deb7e.
// The merge of main's S14/S15 (`316419b`) into S16-S18 (PR 11) changed it;
// main's S15 values were 0x1dfba3885c5c17d4, 0x46202681ac7cc847,
// 0x93e91970c98371da, 0x1dfba3885c5c17d4, 0x9640916bd92a5f6f,
// 0x02bc31155454159f; the S18 values 0xdc5b3cfb097da6d4,
// 0xaea25867b2cddc8e, 0x65d381fb5f11e71b, 0xdc5b3cfb097da6d4,
// 0x8f02abf66578cecd, 0xbf207ae145c7d539.
// S19 L (87 AI keys in the `[ai.*]` tables, defaults = the old constants;
// SAVE 36) changed it; the `6a331cb` values were 0xfd4cb255318ff14b,
// 0x4b86c15c1b14d70e, 0x1062569466d3d092, 0xfd4cb255318ff14b,
// 0x2dc01e1d457558a6, 0x109f8d8cbaad746c.
const BASELINE: [(&str, u64); 6] = [
    ("skirmish ger-usa seed 1 normal", 0x32dccee3437b431e),
    ("skirmish usa-ger seed 7 hard", 0x4102eebc8a1f3dcb),
    ("test_unlock ger-usa seed 1 normal", 0xdc208c6115aeb51c),
    ("example override ger-usa seed 1 normal", 0x32dccee3437b431e),
    ("human ger vs ai usa seed 3 easy", 0xf51754ba5311d071),
    (
        "unit and weapon patch ger-usa seed 1 normal",
        0x5671526d45d49188,
    ),
];

const PATCH: &str = r#"
[ai]
mix_mg_pct = 30
[defs.units."ww2:usa_rifle_squad"]
cost = 300
men = 5
[defs.units."ww2:ger_mg_team"]
recall_cooldown_s = 50
[defs.weapons."ww2:kar98k"]
range_m = 400
"#;

fn baseline_setups() -> Vec<(&'static str, MatchSetup)> {
    let root = s3c_root();
    let defs = load();
    let mut unlock = defs.clone();
    unlock
        .add_rules_override(&root.join("tests/rules_test_unlock.toml"))
        .unwrap_or_else(|e| panic!("{e}"));
    let mut example = defs.clone();
    example
        .apply_override(&root.join("tests/overrides/example.toml"), "ww2:skirmish")
        .unwrap_or_else(|e| panic!("{e}"));
    let mut patched = defs.clone();
    let patch =
        std::env::temp_dir().join(format!("frontline-s4-patch-{}.toml", std::process::id()));
    std::fs::write(&patch, PATCH).unwrap();
    patched
        .apply_override(&patch, "ww2:skirmish")
        .unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_file(&patch);
    let (ger, usa) = ("ww2:germany", "ww2:usa");
    let r = |d: &ModDefs, req: MatchRequest| d.resolve(&req).unwrap_or_else(|e| panic!("{e}"));
    vec![
        (
            BASELINE[0].0,
            r(
                &defs,
                ai_vs_ai("ww2:skirmish", ger, usa, 1, Difficulty::Normal),
            ),
        ),
        (
            BASELINE[1].0,
            r(
                &defs,
                ai_vs_ai("ww2:skirmish", usa, ger, 7, Difficulty::Hard),
            ),
        ),
        (
            BASELINE[2].0,
            r(
                &unlock,
                ai_vs_ai("ww2:skirmish_test_unlock", ger, usa, 1, Difficulty::Normal),
            ),
        ),
        (
            BASELINE[3].0,
            r(
                &example,
                ai_vs_ai("ww2:skirmish", ger, usa, 1, Difficulty::Normal),
            ),
        ),
        (
            BASELINE[4].0,
            r(&defs, MatchRequest::skirmish(3, ger, usa, Difficulty::Easy)),
        ),
        (
            BASELINE[5].0,
            r(
                &patched,
                ai_vs_ai("ww2:skirmish", ger, usa, 1, Difficulty::Normal),
            ),
        ),
    ]
}

#[test]
fn setup_bytes_baseline() {
    let got: Vec<(&str, u64)> = baseline_setups()
        .iter()
        .map(|(n, s)| (*n, setup_hash(s)))
        .collect();
    let show: String = got
        .iter()
        .map(|(n, h)| format!("    (\"{n}\", 0x{h:016x}),\n"))
        .collect();
    assert_eq!(got, BASELINE, "setup bytes changed; now:\n{show}");
}

/// Every def of every kind as one JSON object `{kind: {id: def}}` (keys
/// sorted: serde_json's map is a `BTreeMap`).
fn resolved_json(d: &ModDefs) -> Value {
    fn kind<T: serde::Serialize>(m: &std::collections::BTreeMap<String, T>) -> Value {
        serde_json::to_value(m).expect("defs serialise")
    }
    serde_json::json!({
        "units": kind(&d.squads),
        "weapons": kind(&d.weapons),
        "items": kind(&d.items),
        "factions": kind(&d.factions),
        "maps": kind(&d.maps),
        "rules": kind(&d.rules),
        "vehicles": kind(&d.vehicles),
        "ammo": kind(&d.ammo),
    })
}

/// The S4 canonical view: every kind including training profiles.
fn canonical_json(d: &ModDefs) -> Value {
    let mut v = resolved_json(d);
    v["training"] = serde_json::to_value(&d.training).expect("defs serialise");
    v
}

fn bless() -> bool {
    std::env::var_os("BLESS").is_some()
}

fn read_snapshot(name: &str) -> Option<Value> {
    let text = std::fs::read_to_string(snapshots().join(name)).ok()?;
    Some(serde_json::from_str(&text).expect("snapshot is JSON"))
}

fn write_snapshot(name: &str, v: &Value) {
    std::fs::create_dir_all(snapshots()).unwrap();
    let mut text = serde_json::to_string_pretty(v).unwrap();
    text.push('\n');
    std::fs::write(snapshots().join(name), text).unwrap();
}

/// Paths where `want` has a value `got` lacks or differs from (objects:
/// every key of `want`; anything else: equal).
fn missing(path: &str, want: &Value, got: &Value, out: &mut Vec<String>) {
    match (want, got) {
        (Value::Object(w), Value::Object(g)) => {
            for (k, wv) in w {
                let p = format!("{path}.{k}");
                match g.get(k) {
                    Some(gv) => missing(&p, wv, gv, out),
                    None => out.push(format!("{p}: missing (was {wv})")),
                }
            }
        }
        _ if want == got => {}
        _ => out.push(format!("{path}: {want} -> {got}")),
    }
}

#[test]
fn legacy_view_matches_snapshot() {
    let got = resolved_json(&load());
    let name = "ww2_resolved.json";
    let Some(want) = read_snapshot(name) else {
        // Written once, by the old loader (S4 Part A step 1).
        write_snapshot(name, &got);
        panic!("wrote tests/snapshots/{name}; commit it and run again");
    };
    let mut want = want;
    let mut diffs = s7_moved_vehicle_keys(&mut want, &got);
    missing("", &want, &got, &mut diffs);
    // The same defs, no more and no fewer, per kind.
    for (k, w) in want.as_object().unwrap() {
        let ids = |v: &Value| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>());
        if ids(w) != ids(&got[k]) {
            diffs.push(format!("{k}: ids {:?} -> {:?}", ids(w), ids(&got[k])));
        }
    }
    assert!(
        diffs.is_empty(),
        "the legacy view changed:\n{}",
        diffs.join("\n")
    );
}

/// S7 (`docs/slices/S7-casemate-td.md` 2): the vehicle schema moved
/// `hull.box`, `turret.box`, `[armor]` and `[crew]` into `[[boxes]]` and
/// `[[seats]]`. The old keys must equal the new ones exactly (box 0 =
/// hull, box 1 = turret, plates by group, seats in the old order with the
/// old boxes); then they leave the legacy view.
fn s7_moved_vehicle_keys(want: &mut Value, got: &Value) -> Vec<String> {
    let mut diffs = Vec::new();
    let ids: Vec<String> = want["vehicles"]
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    for id in ids {
        let w = &mut want["vehicles"][&id];
        let g = &got["vehicles"][&id];
        let mut same = |what: &str, a: &Value, b: &Value| {
            if a != b {
                diffs.push(format!("vehicles.{id}: {what}: {a} -> {b}"));
            }
        };
        same("hull.box", &w["hull"]["box"], &g["boxes"][0]["box"]);
        same("turret.box", &w["turret"]["box"], &g["boxes"][1]["box"]);
        same(
            "box ids",
            &serde_json::json!(["hull", "turret"]),
            &serde_json::json!([g["boxes"][0]["id"], g["boxes"][1]["id"]]),
        );
        for (b, part) in ["hull", "turret"].iter().enumerate() {
            for grp in ["front", "side", "rear", "top"] {
                same(
                    &format!("armor.{part}_{grp}"),
                    &w["armor"][format!("{part}_{grp}")],
                    &g["boxes"][b]["armor"][grp],
                );
            }
        }
        let roles: Vec<Value> = w["crew"]["seats"].as_array().cloned().unwrap_or_default();
        let seats = g["seats"].as_array().cloned().unwrap_or_default();
        same(
            "crew.seats",
            &Value::Array(roles.clone()),
            &Value::Array(seats.iter().map(|s| s["role"].clone()).collect()),
        );
        for (k, r) in roles.iter().enumerate() {
            let r = r.as_str().unwrap_or("");
            same(
                &format!("crew.boxes.{r}"),
                &w["crew"]["boxes"][r],
                &seats.get(k).map_or(Value::Null, |s| s["box"].clone()),
            );
        }
        let o = w.as_object_mut().unwrap();
        o.remove("armor");
        o.remove("crew");
        o["hull"].as_object_mut().unwrap().remove("box");
        o["turret"].as_object_mut().unwrap().remove("box");
    }
    diffs
}

#[test]
fn canonical_view_matches_snapshot() {
    let got = canonical_json(&live());
    let name = "ww2_canonical.json";
    match read_snapshot(name) {
        Some(want) if !bless() => {
            let mut diffs = Vec::new();
            missing("", &want, &got, &mut diffs);
            missing("", &got, &want, &mut diffs);
            assert!(
                diffs.is_empty(),
                "the canonical view changed (BLESS=1 to accept):\n{}",
                diffs.join("\n")
            );
        }
        _ => {
            write_snapshot(name, &got);
            if !bless() {
                panic!("wrote tests/snapshots/{name}; commit it and run again");
            }
        }
    }
}

/// The legacy expansion keeps today's men exactly (S4-2): an MG team is
/// three MG gunners, an AT team a launcher and a rifleman, a crew one SMG
/// and pistols; every soldier card has its role's tag and capabilities.
#[test]
fn legacy_cards_expand_to_todays_men() {
    let d = load();
    let slots = |id: &str| -> Vec<(String, u8, String)> {
        d.squads[id]
            .members
            .iter()
            .map(|m| (m.slot.clone(), m.count, m.weapon.clone()))
            .collect()
    };
    let s = |a: &str, n: u8, w: &str| (a.to_owned(), n, w.to_owned());
    assert_eq!(
        slots("ww2:ger_mg_team"),
        [s("leader", 1, "ww2:mg42"), s("weapon", 2, "ww2:mg42")]
    );
    assert_eq!(
        slots("ww2:usa_bazooka_team"),
        [
            s("leader", 1, "ww2:m9_bazooka"),
            s("sidearm", 1, "ww2:m1_garand")
        ]
    );
    assert_eq!(
        slots("ww2:ger_tank_crew"),
        [s("leader", 1, "ww2:mp40"), s("sidearm", 4, "ww2:p38")]
    );
    let rifle = &d.squads["ww2:ger_rifle_squad"];
    assert_eq!(rifle.tags, ["line"]);
    assert_eq!(rifle.capabilities, ["dig_basic", "recrew"]);
    assert_eq!(rifle.members[0].items.get("ww2:stielhandgranate"), Some(&2));
    assert_eq!((rifle.cooldown_s, rifle.unlock_s), (Some(24), Some(0)));
    assert!(d.squads["ww2:ger_mortar_team"].has_capability("fire_mission"));
    assert!(d.squads["ww2:usa_bazooka_team"].has_capability("at_hunt"));
    assert!(d.squads["ww2:usa_engineer_squad"].has_capability("dig_full"));
    assert!(d.squads["ww2:ger_tank_crew"].has_capability("vehicle_crew"));
    let tank = &d.squads["ww2:ger_pz4_h_squad"];
    assert_eq!(tank.tags, ["vehicle"]);
    assert!(tank.members.is_empty() && tank.capabilities.is_empty());
    assert_eq!(tank.cooldown_s, None);
    assert_eq!(d.training.len(), 4);
    assert!(d.training["ww2:training_regular"].is_regular());
    assert!(!d.training["ww2:training_conscript"].is_regular());
}

/// One man a member slot of a card, slot names cleared (`count` 1 each).
fn man_for_man(s: &mut MatchSetup) {
    for t in &mut s.squad_types {
        let mut men = Vec::new();
        for m in &t.members {
            for _ in 0..m.count {
                let mut one = m.clone();
                one.slot.clear();
                one.count = 1;
                men.push(one);
            }
        }
        t.members = men;
    }
}

/// S14 plan 4.2: with `[flame] enabled` 0 the Sturmpioniergruppe and the
/// Assault Section spawn exactly the men of `<BASE>` (a27ce63), man for
/// man (weapon, sidearm, items, traits, rounds), and the whole setup is
/// otherwise equal: the reference is the live mod with those two cards'
/// members put back from `fixtures/s14_base/`. With 1 each card has a flame
/// man and the derived `flame` capability. Control: the flame-on setup
/// differs from the reference.
#[test]
fn flame_off_cards_spawn_todays_men() {
    use frontline_content::MemberDef;
    use frontline_content::setup::Capability;
    let cards = [
        ("ww2:ger_sturmpioniergruppe", "ger_sturmpioniergruppe.toml"),
        ("ww2:usa_assault_section", "usa_assault_section.toml"),
    ];
    let mut live = live();
    // S14-ai Build D: the shipped switch is on; the flame-off resolve is
    // the one compared with the old cards.
    for r in live.rules.values_mut() {
        if let Some(f) = r.flame.as_mut() {
            f.enabled = 0;
        }
    }
    let mut base = live.clone();
    for (id, file) in cards {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/s14_base")
            .join(file);
        let raw: toml::Value = toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let members: Vec<MemberDef> = raw["members"].clone().try_into().unwrap();
        let d = base.squads.get_mut(id).unwrap();
        d.members = members;
        d.capabilities.retain(|c| c != "flame");
    }
    let req = MatchRequest::skirmish(1, "ww2:germany", "ww2:usa", Difficulty::Normal);
    let mut got = live.resolve(&req).unwrap();
    let mut want = base.resolve(&req).unwrap();
    assert_eq!(got.rules.flame.enabled, 0, "the switch is off here");
    for (id, _) in cards {
        let t = got.squad_type_index(id).unwrap() as usize;
        assert!(!got.squad_types[t].has(Capability::Flame), "{id}: no flame");
    }
    man_for_man(&mut got);
    man_for_man(&mut want);
    for (id, _) in cards {
        let t = got.squad_type_index(id).unwrap() as usize;
        assert_eq!(got.squad_types[t], want.squad_types[t], "{id} man for man");
    }
    assert!(got == want, "the setups differ outside the two cards");
    // Flame on: a flame man, his assistant, the capability.
    let mut on = live.clone();
    on.rules
        .values_mut()
        .for_each(|r| r.flame.get_or_insert_with(Default::default).enabled = 1);
    let mut lit = on.resolve(&req).unwrap();
    for (id, _) in cards {
        let t = lit.squad_type_index(id).unwrap() as usize;
        let ty = &lit.squad_types[t];
        assert!(ty.has(Capability::Flame), "{id}: flame");
        let flame = ty
            .members
            .iter()
            .filter(|m| {
                lit.weapons[m.weapon as usize].class == frontline_content::WeaponClass::Flame
            })
            .count();
        assert_eq!(flame, 1, "{id}: one flame man");
        assert_eq!(
            ty.men,
            if id.contains("sturm") { 8 } else { 12 },
            "{id}: size kept"
        );
    }
    man_for_man(&mut lit);
    assert!(lit != want, "control: flame on differs");
}
