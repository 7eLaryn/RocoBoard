use battle_core::{event_at, State};
use chrono::{TimeZone, Utc};
use serde_json::{json, Value};
fn new_state() -> State {
    let mut s = State::new();
    s.pet_names.insert("3398".into(), "星尘虫".into());
    s.pet_names.insert("3209".into(), "小翼龙".into());
    s.natures.insert(19, "慎重".into());
    s.natures.insert(21, "胆小".into());
    s
}
fn at_rfc(epoch: f64) -> String {
    Utc.timestamp_millis_opt((epoch * 1000.0) as i64)
        .single()
        .unwrap()
        .to_rfc3339()
}
fn dice_enter(now: f64, actor: i64, at_ms: i64) -> Value {
    json!({"kind":"dice_enter","at":at_rfc(now),"event":{"actor":actor,"atMs":at_ms,"level":43,"shield":284,"hp":142,"shieldMax":284,
        "body":{"form":9006,"petName":"龙棋士","nature":19,"natureName":"慎重","blood":11,"gender":1,"height":15,"weight":464,"voice":-89,"guess":[3398]}}})
}
fn dice_reveal(now: f64, at_ms: i64) -> Value {
    json!({"kind":"dice_reveal","at":at_rfc(now),"event":{"atMs":at_ms,"source":"swap","level":43,
        "body":{"form":3398,"petName":"星尘虫","nature":19,"natureName":"慎重","blood":11,"gender":1,"height":15,"weight":464,"voice":-89}}})
}
fn dice_settle(now: f64, at_ms: i64) -> Value {
    json!({"kind":"dice_settle","at":at_rfc(now),"event":{"atMs":at_ms}})
}

#[test]
fn replay_pve_events_lifecycle() {
    let event = |id: &str, stage: &str, time: i64| {
        json!({"kind":"pve_battle", "at":at_rfc(time as f64),
            "event":{"id":id,"stage":stage,"atMs":time * 1000,
            "pet":{"species":"测试精灵","baseConfId":123,"natureId":30,"nature":"踏实"}}})
    };
    let rows = [
        event("first", "enter", 1010),
        event("first", "end", 1018),
        event("second", "enter", 1024),
        event("second", "end", 1033),
    ];
    let mut s = new_state();
    let t1 = event_at(&rows[0]).unwrap();
    s.handle(&rows[0], t1 + 0.1);
    assert_eq!(s.battles.len(), 1);
    let b = &s.battles[0];
    let id = rows[0]["event"]["id"].as_str().unwrap().to_string();
    assert_eq!(b["id"], json!(format!("v3-pve-{}", id)));
    assert_eq!(b["event_kind"], "pve_battle:enter");
    assert_eq!(b["rev"], 1);
    assert_eq!(b["in_battle"], true);
    assert_eq!(b["settled"], false);
    assert_eq!(b["popup_trigger"], "enter");
    let raw = &b["units"][0]["raw"];
    assert_eq!(
        raw["nature"],
        Value::Null,
        "placeholder 30/踏实 must be unknown"
    );
    let t2 = event_at(&rows[1]).unwrap();
    s.handle(&rows[1], t2 + 0.1);
    let b = &s.battles[0];
    assert_eq!(b["event_kind"], "pve_battle:end");
    assert_eq!(b["rev"], 2);
    assert_eq!(b["settled"], true);
    assert_eq!(b["in_battle"], false);
    assert!((b["ended_at"].as_f64().unwrap() - t2).abs() < 0.01);
    assert!(s.active.is_none());
    // next battle
    let t3 = event_at(&rows[2]).unwrap();
    s.handle(&rows[2], t3 + 0.1);
    assert_eq!(s.battles.len(), 2);
    assert_eq!(s.battles[0]["in_battle"], true);
    let t4 = event_at(&rows[3]).unwrap();
    s.handle(&rows[3], t4 + 0.1);
    assert!(s.active.is_none());
    assert_eq!(s.battles[0]["ended_at"], t4);
}

#[test]
fn dice_enter_reveal_settle_uses_wrapper_time_not_frozen_atms() {
    let mut s = new_state();
    let t0 = 1_800_000_000.0f64;
    let at_ms = (t0 * 1000.0) as i64;
    s.handle(&dice_enter(t0, 123, at_ms), t0);
    assert_eq!(s.battles.len(), 1);
    let id = s.battles[0]["id"].as_str().unwrap().to_string();
    assert_eq!(id, format!("v3-dice-123-{}", at_ms));
    assert_eq!(s.battles[0]["rev"], 1);
    assert_eq!(s.battles[0]["event_kind"], "dice_enter");
    assert_eq!(s.battles[0]["in_battle"], true);
    assert_eq!(s.battles[0]["species_candidates"], json!(["星尘虫"]));
    assert!(s.longqi_active);
    s.handle(&dice_reveal(t0 + 8.0, at_ms), t0 + 8.0);
    let b = &s.battles[0];
    assert_eq!(b["rev"], 2);
    assert_eq!(b["event_kind"], "dice_reveal");
    assert_eq!(b["in_battle"], true);
    assert_eq!(b["settled"], false);
    assert_eq!(b["units"][0]["raw"]["name"], "星尘虫");
    assert_eq!(b["species_hint"], "星尘虫");
    assert_eq!(b["species_candidates"], json!([]));
    assert_eq!(b["started_at"], json!(t0));
    s.handle(&dice_settle(t0 + 12.0, at_ms), t0 + 12.0);
    let b = &s.battles[0];
    assert_eq!(b["rev"], 3);
    assert_eq!(b["event_kind"], "dice_settle");
    assert_eq!(b["settled"], true);
    assert_eq!(b["in_battle"], false);
    assert!(
        (b["ended_at"].as_f64().unwrap() - (t0 + 12.0)).abs() < 1e-6,
        "settle must use wrapper at, not frozen atMs"
    );
    assert!(s.active.is_none());
    assert!(!s.longqi_active);
}

#[test]
fn stale_reveal_updates_matching_active_battle_only() {
    let mut s = new_state();
    let t0 = 1_800_000_100.0f64;
    let at_ms = (t0 * 1000.0) as i64;
    s.handle(&dice_enter(t0, 5, at_ms), t0);
    // reveal wrapper.at 22s older than now -> stale but matching atMs: silent apply
    let reveal_at = t0 + 1.0;
    s.handle(&dice_reveal(reveal_at, at_ms), reveal_at + 30.0);
    let b = &s.battles[0];
    assert_eq!(b["rev"], 2);
    assert_eq!(b["event_kind"], "dice_reveal");
    assert_eq!(b["units"][0]["raw"]["name"], "星尘虫");
    assert_eq!(b["popup_trigger"], "enter");
    // mismatched atMs reveal must not overwrite the active battle
    let bad = dice_reveal(reveal_at + 1.0, at_ms - 60000);
    s.handle(&bad, reveal_at + 31.0);
    assert_eq!(s.battles[0]["rev"], 2);
    assert_eq!(s.battles[0]["units"][0]["raw"]["name"], "星尘虫");
    // stale settle still closes active battle
    s.handle(&dice_settle(t0 + 4.0, at_ms), t0 + 40.0);
    let b = &s.battles[0];
    assert_eq!(b["settled"], true);
    assert_eq!(b["in_battle"], false);
    assert!(s.active.is_none());
    assert!(!s.longqi_active);
    assert!((b["ended_at"].as_f64().unwrap() - (t0 + 4.0)).abs() < 1e-6);
}

#[test]
fn stale_pve_end_closes_active_and_capture_creates_record() {
    let mut s = new_state();
    let enter = json!({"kind":"pve_battle","at":at_rfc(1000.0),"event":{"id":"abc","stage":"enter","atMs":1000000,
        "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,"natureId":30,"nature":"踏实","gender":1,"height":170,"weight":89891,"voice":28,"hp":288}}});
    s.handle(&enter, 1000.0);
    assert_eq!(s.battles.len(), 1);
    let cap = json!({"kind":"pet_acquired","at":at_rfc(1005.0),"event":{"pet":{"gid":101,"species":"恶魔狼","nature":10,"base_conf_id":3011,"level":39,"gender":1,"height":170,"weight":89891,"voice":28}}});
    s.handle(&cap, 1005.0);
    // Capture now updates the existing battle card in place instead of adding a second "capture refresh" row.
    assert_eq!(s.battles.len(), 1, "no duplicate capture row");
    let c = s
        .battles
        .iter()
        .find(|b| b["id"] == "v3-pve-abc")
        .expect("battle card");
    assert_eq!(c["pet_state"], "caught");
    assert_eq!(c["captured_in_longqi"], false);
    assert_eq!(c["popup_trigger"], "capture");
    assert!(c["caught"].is_object());
    assert!(s.battles.iter().all(|b| b["id"] != "v3-101"));
    // stale pve end (15s old) must still settle the same card and keep it captured
    let end = json!({"kind":"pve_battle","at":at_rfc(1010.0),"event":{"id":"abc","stage":"end","atMs":1010000}});
    s.handle(&end, 1025.0);
    let b = s.battles.iter().find(|b| b["id"] == "v3-pve-abc").unwrap();
    assert_eq!(b["settled"], true);
    assert_eq!(b["in_battle"], false);
    assert_eq!(b["pet_state"], "caught");
    assert_eq!(s.battles.len(), 1);
    assert!(s.active.is_none());
}

#[test]
fn legacy_state_normalization_and_nondefault_nature() {
    let mut s = new_state();
    let mut enter = json!({"kind":"pve_battle","at":at_rfc(2000.0),"event":{"id":"future","stage":"enter","atMs":2000000,
        "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,"natureId":17,"nature":"温顺","gender":1,"height":170,"weight":89891,"voice":28,"hp":288}}});
    s.handle(&enter, 2000.0);
    assert_eq!(s.battles[0]["units"][0]["raw"]["nature"], 17);
    let _ = s.battles[0].as_object_mut().unwrap().remove("units");
    enter = json!({"kind":"pve_battle","at":at_rfc(2010.0),"event":{"id":"future2","stage":"enter","atMs":2010000,
        "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,"natureId":17,"nature":"温顺","gender":1,"height":170,"weight":89891,"voice":28,"hp":288}}});
    s.handle(&enter, 2010.0);
    assert_eq!(s.battles[0]["units"][0]["raw"]["nature"], 17);
    s.battles.push(json!({"id":"v3-dice-old","event_kind":"dice_settle","settled":true,"in_battle":true,"started_at":100.0,"ended_at":110.0,"units":[{"raw":{}}]}));
    s.battles.push(json!({"id":"v3-dice-stale","event_kind":"dice_enter","settled":false,"in_battle":true,"started_at":100.0,"ended_at":null,"units":[{"raw":{}}]}));
    s.normalize_loaded(5000.0);
    let old = s.battles.iter().find(|b| b["id"] == "v3-dice-old").unwrap();
    let stale = s
        .battles
        .iter()
        .find(|b| b["id"] == "v3-dice-stale")
        .unwrap();
    assert_eq!(old["in_battle"], false);
    assert_eq!(stale["in_battle"], false);
    assert_eq!(stale["settled"], true);
}

#[test]
fn suspected_shiny_darkgold_then_revealed_shiny_is_confirmed() {
    let mut s = new_state();
    let t0 = 1_800_000_200.0f64;
    let ms = (t0 * 1000.0) as i64;
    let enter = json!({"kind":"dice_enter","at":at_rfc(t0),"event":{"actor":42,"atMs":ms,"level":41,"shield":480,"hp":160,"shieldMax":480,"suspected":true,
        "body":{"form":9006,"petName":"龙棋士","nature":21,"natureName":"胆小","blood":8,"gender":1,"height":81,"weight":33761,"voice":38,"drop":true,"elements":[10,15],"guess":[3209]}}});
    s.handle(&enter, t0);
    let id = s.battles[0]["id"].as_str().unwrap().to_string();
    let b = s.battles.iter().find(|b| b["id"] == id).unwrap();
    assert_eq!(b["event_kind"], "dice_enter");
    assert_eq!(
        b["mutation_pred"]["shiny"], true,
        "suspected=true becomes dark-gold prediction"
    );
    assert_eq!(b["suspected"]["shiny"], true);
    assert!(
        b["shield_break"].get("shiny").is_none(),
        "pre-shield is prediction, not confirmation"
    );

    let reveal = json!({"kind":"dice_reveal","at":at_rfc(t0 + 9.3),"event":{"atMs":ms,"source":"swap","level":41,
        "body":{"form":3209,"petName":"小翼龙","nature":21,"natureName":"胆小","blood":8,"gender":1,"height":81,"weight":33761,"voice":38,"shiny":true,"drop":true,"elements":[10,15]}}});
    s.handle(&reveal, t0 + 9.3);
    let b = s.battles.iter().find(|b| b["id"] == id).unwrap();
    assert_eq!(b["event_kind"], "dice_reveal");
    assert_eq!(
        b["shield_break"]["shiny"], true,
        "reveal body.shiny=true is confirmed shiny"
    );
    assert!(b["mutation_pred"].is_null());
    assert!(b["suspected"].is_null());
    assert_eq!(b["species_hint"], "小翼龙");

    s.handle(
        &json!({"kind":"dice_settle","at":at_rfc(t0 + 12.0),"event":{"atMs":ms}}),
        t0 + 12.0,
    );
    let b = s.battles.iter().find(|b| b["id"] == id).unwrap();
    assert_eq!(b["settled"], true);
    assert_eq!(
        b["shield_break"]["shiny"], true,
        "confirmed shiny survives settle and keeps full-gold FX"
    );
}

#[test]
fn reveal_without_shiny_clears_prediction_and_maps_colorful() {
    let mut s = new_state();
    let t0 = 1_800_000_300.0f64;
    let ms = (t0 * 1000.0) as i64;
    let enter = json!({"kind":"dice_enter","at":at_rfc(t0),"event":{"actor":55,"atMs":ms,"level":41,"shield":320,"hp":160,"shieldMax":320,"suspected":true,
        "body":{"form":9006,"petName":"龙棋士","nature":23,"blood":8,"gender":2,"height":78,"weight":32250,"voice":-5,"drop":true,"guess":[3209]}}});
    s.handle(&enter, t0);
    let reveal = json!({"kind":"dice_reveal","at":at_rfc(t0 + 9.0),"event":{"atMs":ms,"source":"swap","level":41,
        "body":{"form":3209,"petName":"小翼龙","nature":23,"blood":8,"gender":2,"height":78,"weight":32250,"voice":-5,"drop":true}}});
    s.handle(&reveal, t0 + 9.0);
    let b = s
        .battles
        .iter()
        .find(|b| b["event_kind"] == "dice_reveal")
        .unwrap();
    assert!(
        b["mutation_pred"].is_null(),
        "actual non-shiny reveal removes dark gold"
    );
    assert!(b["shield_break"].get("shiny").is_none());
    assert!(b["shield_break"].get("colorful").is_none());

    // Suspicion that never gets confirmed is cleared on settle.
    let t1 = t0 + 100.0;
    let ms1 = (t1 * 1000.0) as i64;
    let mut enter2 = enter.clone();
    enter2["at"] = json!(at_rfc(t1));
    enter2["event"]["actor"] = json!(56);
    enter2["event"]["atMs"] = json!(ms1);
    s.handle(&enter2, t1);
    s.handle(
        &json!({"kind":"dice_settle","at":at_rfc(t1 + 10.0),"event":{"atMs":ms1}}),
        t1 + 10.0,
    );
    let b = s
        .battles
        .iter()
        .find(|b| b["settled"] == true && b["dice"]["actor"] == 56)
        .unwrap();
    assert!(b["mutation_pred"].is_null());
    assert!(b["suspected"].is_null());

    // Colorful flag (and combined shiny+colorful) maps to confirmation flags.
    let t2 = t1 + 100.0;
    let ms2 = (t2 * 1000.0) as i64;
    let mut enter3 = enter.clone();
    enter3["at"] = json!(at_rfc(t2));
    enter3["event"]["actor"] = json!(57);
    enter3["event"]["atMs"] = json!(ms2);
    s.handle(&enter3, t2);
    let reveal3 = json!({"kind":"dice_reveal","at":at_rfc(t2 + 5.0),"event":{"atMs":ms2,"source":"swap","level":41,
        "body":{"form":3209,"petName":"小翼龙","nature":23,"blood":8,"gender":2,"height":78,"weight":32250,"voice":-5,"colorful":true,"shiny":true}}});
    s.handle(&reveal3, t2 + 5.0);
    let b = s.battles.iter().find(|b| b["dice"]["actor"] == 57).unwrap();
    assert_eq!(b["shield_break"]["shiny"], true);
    assert_eq!(b["shield_break"]["colorful"], true);
}

#[test]
fn out_of_battle_capture_is_optional_gid_deduped_and_refreshes_in_place() {
    let t0 = 1_800_000_500.0f64;
    let event = |t: f64, talent: i64| {
        json!({"kind":"pet_acquired","at":at_rfc(t),"event":{"pet":{
        "gid":77001,"species":"小翼龙","base_conf_id":3209,"level":12,"mutation":0,"blood":11,"voice":0,
        "attributes":{"attack":{"talent":talent},"hp":{"talent":0}},"medal_items":[{"id":1001,"name":"大块头","icon":"icons/medal/img_MedalIcon_Huge.webp"}]}}})
    };
    let mut off = new_state();
    off.handle(&event(t0, 48), t0);
    assert!(
        off.wild_captures.is_empty(),
        "feature default/off must ignore outside captures"
    );
    let mut s = new_state();
    s.capture_outside_enabled = true;
    s.handle(&event(t0, 48), t0);
    assert_eq!(s.wild_captures.len(), 1);
    let w = &s.wild_captures[0];
    assert_eq!(w["id"], "wild-77001");
    assert_eq!(w["capture_seq"], 1);
    assert_eq!(w["pet_state"], "caught");
    assert_eq!(w["captured_at"], t0);
    assert_eq!(w["caught"]["bonus_stats"], json!(["物攻"]));
    let v = s.version;
    let changed = json!({"kind":"pet_changed","at":at_rfc(t0 + 1.0),"event":{"pet":{
        "gid":77001,"species":"小翼龙","base_conf_id":3209,"level":12,"mutation":0,"blood":11,
        "attributes":{"attack":{"talent":48},"hp":{"talent":60}}}}});
    s.handle(&changed, t0 + 1.0);
    assert_eq!(
        s.wild_captures.len(),
        1,
        "pet_changed updates same wild record, never adds a row"
    );
    assert_eq!(
        s.wild_captures[0]["captured_at"], t0,
        "original capture time is kept"
    );
    assert_eq!(s.wild_captures[0]["capture_seq"], 1);
    assert_eq!(
        s.wild_captures[0]["caught"]["bonus_stats"],
        json!(["物攻", "生命"])
    );
    assert_eq!(s.wild_captures[0]["rev"], 2);
    assert!(s.version > v);
}

#[test]
fn dice_card_updates_in_place_fighting_shield_broken_caught_then_refresh() {
    let mut s = new_state();
    let t0 = 1_800_000_400.0f64;
    let ms = (t0 * 1000.0) as i64;
    let enter = json!({"kind":"dice_enter","at":at_rfc(t0),"event":{"actor":77,"atMs":ms,"level":41,"shield":480,"hp":160,"shieldMax":480,"suspected":true,
        "body":{"form":9006,"petName":"龙棋士","nature":21,"blood":8,"gender":1,"height":81,"weight":33761,"voice":38,"drop":true,"elements":[10,15],"guess":[3209]}}});
    s.handle(&enter, t0);
    assert_eq!(s.battles.len(), 1);
    assert_eq!(s.battles[0]["pet_state"], "fighting");
    let id = s.battles[0]["id"].as_str().unwrap().to_string();
    let reveal = json!({"kind":"dice_reveal","at":at_rfc(t0 + 8.0),"event":{"atMs":ms,"source":"swap","level":41,
        "body":{"form":3209,"petName":"小翼龙","nature":21,"blood":8,"gender":1,"height":81,"weight":33761,"voice":38,"shiny":true,"drop":true,"elements":[10,15]}}});
    s.handle(&reveal, t0 + 8.0);
    assert_eq!(s.battles.len(), 1);
    assert_eq!(s.battles[0]["pet_state"], "shield_broken");
    assert_eq!(s.battles[0]["shield_break"]["shiny"], true);
    let capture = json!({"kind":"pet_acquired","at":at_rfc(t0 + 10.0),"event":{"pet":{
        "gid":99001,"species":"小翼龙","base_conf_id":3209,"level":41,"mutation":1,"blood":8,"nature":21,"gender":1,"height":81,"weight":33761,"voice":38,
        "attributes":{"attack":{"talent":48},"hp":{"talent":60},"defense":{"talent":0}}
    }}});
    s.handle(&capture, t0 + 10.0);
    assert_eq!(
        s.battles.len(),
        1,
        "capture must refresh the same card, not add v3-99001"
    );
    let b = &s.battles[0];
    assert_eq!(b["id"], id);
    assert_eq!(b["pet_state"], "caught");
    assert_eq!(b["in_battle"], false);
    assert_eq!(b["popup_trigger"], "capture");
    assert_eq!(b["units"].as_array().unwrap().len(), 1);
    assert_eq!(b["units"][0]["raw"]["name"], "小翼龙");
    assert_eq!(b["caught"]["enemy_gid"], 99001);
    assert_eq!(b["caught"]["bonus_stats"], json!(["物攻", "生命"]));
    assert_eq!(b["shield_break"]["shiny"], true);
    let popup_after_capture = b["popup_seq"].clone();
    // Later pet_changed silently refreshes the same captured row and its bonuses, without a new row/popup.
    let changed = json!({"kind":"pet_changed","at":at_rfc(t0 + 20.0),"event":{"pet":{
        "gid":99001,"species":"小翼龙","base_conf_id":3209,"level":41,"mutation":1,"blood":8,"nature":21,"gender":1,"height":81,"weight":33761,"voice":38,
        "attributes":{"attack":{"talent":60},"hp":{"talent":60},"defense":{"talent":0},"speed":{"talent":48}}
    }}});
    s.handle(&changed, t0 + 20.0);
    assert_eq!(s.battles.len(), 1);
    let b = &s.battles[0];
    assert_eq!(b["id"], id);
    assert_eq!(b["pet_state"], "caught");
    assert_eq!(b["popup_seq"], popup_after_capture);
    assert_eq!(b["caught"]["bonus_stats"], json!(["物攻", "生命", "速度"]));
    let attack = b["units"][0]["raw"]["stat_list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "物攻")
        .unwrap();
    assert_eq!(attack["talent"], 10.0);
    // Settle closes the same card; it remains caught and still has no duplicate row.
    s.handle(
        &json!({"kind":"dice_settle","at":at_rfc(t0 + 22.0),"event":{"atMs":ms}}),
        t0 + 22.0,
    );
    assert_eq!(s.battles.len(), 1);
    let b = &s.battles[0];
    assert_eq!(b["id"], id);
    assert_eq!(b["settled"], true);
    assert_eq!(b["pet_state"], "caught");
    assert!(s.battles.iter().all(|x| x["id"] != "v3-99001"));
}

#[test]
fn live_capture_exposes_bonus_stats_immediately_and_caps_at_ten() {
    let mut s = new_state();
    let enter = json!({"kind":"pve_battle","at":at_rfc(3500.0),"event":{"id":"bonus","stage":"enter","atMs":3500000,
        "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,"gender":1,"height":170,"weight":89891,"voice":28,"hp":288}}});
    s.handle(&enter, 3500.0);
    let cap = json!({"kind":"pet_acquired","at":at_rfc(3505.0),"event":{"pet":{
    "gid":82001,"species":"恶魔狼","base_conf_id":3011,"level":39,"mutation":0,"blood":11,
    "attributes":{
        "hp":{"talent":10,"base":22},"attack":{"talent":48,"base":19},"defense":{"talent":0,"base":8},
        "spAttack":{"talent":60,"base":20},"spDefense":{"talent":72,"base":15},"speed":{"talent":999,"base":12}
    }}}});
    s.handle(&cap, 3505.0);
    let c = s
        .battles
        .iter()
        .find(|b| b["id"] == "v3-pve-bonus")
        .expect("same battle card now captured");
    assert_eq!(s.battles.len(), 1);
    assert_eq!(c["pet_state"], "caught");
    let stats = c["units"][0]["raw"]["stat_list"].as_array().unwrap();
    let talent = |name: &str| {
        stats.iter().find(|x| x["name"] == name).unwrap()["talent"]
            .as_f64()
            .unwrap()
    };
    assert_eq!(talent("物攻"), 8.0);
    assert_eq!(talent("生命"), 10.0);
    assert_eq!(talent("魔攻"), 10.0);
    // Raw values above 60 (or otherwise above +10 after scaling) are clamped to +10.
    assert_eq!(talent("魔防"), 10.0);
    assert_eq!(talent("速度"), 10.0);
    assert_eq!(talent("物防"), 0.0);
    let bonuses: Vec<&str> = c["caught"]["bonus_stats"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|x| x.as_str())
        .collect();
    for want in ["物攻", "生命", "魔攻", "魔防", "速度"] {
        assert!(bonuses.contains(&want), "missing {} in {:?}", want, bonuses);
    }
    assert!(!bonuses.contains(&"物防"));
}

#[test]
fn capture_and_pve_mutation_flags_match_v3_mapping() {
    let cases = [
        (81001, 8, 11, "colorful"),
        (81002, 1, 11, "shiny"),
        (81003, 9, 11, "shiny"),
        (81005, 0, 24, "fantastic"),
        (81006, 0, 23, "nightmare"),
        (81004, 10, 11, "shiny"),
        (81007, 32, 11, "mut32"),
    ];
    for (idx, (gid, mutation, blood, flag)) in cases.iter().enumerate() {
        let mut s = new_state();
        let bid = format!("mut{}", gid);
        let enter = json!({"kind":"pve_battle","at":at_rfc(3000.0),"event":{"id":bid,"stage":"enter","atMs":3000000,
            "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,"gender":1,"height":170,"weight":89891,"voice":28,"hp":288}}});
        s.handle(&enter, 3000.0);
        let cap = json!({"kind":"pet_acquired","at":at_rfc(3005.0 + idx as f64 * 0.1),"event":{"pet":{
            "gid":gid,"species":"恶魔狼","base_conf_id":3011,"level":39,"gender":1,"height":170,"weight":89891,"voice":28,
            "mutation":mutation,"blood":blood}}});
        s.handle(&cap, 3005.0 + idx as f64 * 0.1);
        assert_eq!(s.battles.len(), 1, "capture merged into pve battle");
        let c = &s.battles[0];
        assert_eq!(c["shield_break"][flag], true, "gid {} flag {}", gid, flag);
        assert_eq!(c["units"][0]["raw"]["mutation_type"], *mutation);
        if *gid == 81004 {
            assert_eq!(c["shield_break"]["colorful"], true);
        }
    }
}

#[test]
fn pve_enter_and_refresh_expose_blood_mutation_flags() {
    let mut s = new_state();
    let enter = json!({"kind":"pve_battle","at":at_rfc(4000.0),"event":{"id":"blood","stage":"enter","atMs":4000000,
        "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,"gender":1,"height":170,"weight":89891,"voice":28,"hp":288,"bloodId":24}}});
    s.handle(&enter, 4000.0);
    let b = s
        .battles
        .iter()
        .find(|b| b["id"] == "v3-pve-blood")
        .unwrap();
    assert_eq!(b["shield_break"]["fantastic"], true);
    assert_eq!(b["shield_break"]["name"], "恶魔狼");
    let update = json!({"kind":"pve_battle","at":at_rfc(4001.0),"event":{"id":"blood","stage":"enter","atMs":4001000,
        "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,"gender":1,"height":171,"weight":89891,"voice":28,"hp":280,"bloodId":23}}});
    s.handle(&update, 4001.0);
    let b = s
        .battles
        .iter()
        .find(|b| b["id"] == "v3-pve-blood")
        .unwrap();
    assert_eq!(b["shield_break"]["nightmare"], true);
    assert_eq!(b["shield_break"].get("fantastic"), None);
}

fn wolf_encounter(stage: &str, at: f64) -> Value {
    // Reduced v3.1.4 PVE example. The captured pet has only a numeric
    // base_conf_id and a nickname, with the same measurements as on entry.
    json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":"wolf","stage":stage,
        "atMs":(at*1000.) as i64, "pet":{"species":"恶魔狼","baseConfId":3011,"level":39,
        "height":170,"weight":89891,"voice":28,"voiceKnown":true,"hp":288}}})
}

fn wolf_capture(at: f64) -> Value {
    json!({"kind":"pet_acquired","at":at_rfc(at),"event":{"pet":{
        "gid":10,"base_conf_id":3011,"name":"昵称","level":39,"height":170,"weight":89891,
        "voice":28,"nature":10,"attributes":{"attack":{"talent":48}},"medal_ids":[1010]}}})
}

#[test]
fn acquisitions_require_identity_even_in_active_or_just_finished_encounters() {
    let mut s = new_state();
    s.capture_outside_enabled = true;
    s.handle(&wolf_encounter("enter", 1000.), 1000.);
    let mut other = wolf_capture(1001.);
    other["event"]["pet"]["gid"] = json!(11);
    other["event"]["pet"]["base_conf_id"] = json!(3209);
    other["event"]["pet"]["species"] = json!("小翼龙");
    s.handle(&other, 1001.);
    assert!(s.battles[0]["caught"].is_null());
    assert_eq!(s.wild_captures[0]["gid"], 11);
    s.handle(&wolf_encounter("end", 1002.), 1002.);
    let mut different_wolf = wolf_capture(1003.);
    different_wolf["event"]["pet"]["gid"] = json!(12);
    different_wolf["event"]["pet"]["voice"] = json!(20);
    s.handle(&different_wolf, 1003.);
    assert_eq!(s.wild_captures.len(), 2);
    assert_eq!(s.battles.len(), 1);
    assert!(s.battles[0]["caught"].is_null());
    // A genuine capture at the exact documented 60-second boundary still belongs here.
    let mut expired = s.clone();
    expired.handle(&wolf_capture(1062.1), 1062.1);
    assert!(expired.battles[0]["caught"].is_null());
    assert_eq!(expired.wild_captures.len(), 3);
    s.handle(&wolf_capture(1062.), 1062.);
    assert_eq!(s.battles[0]["pet_state"], "caught");
    assert_eq!(s.battles[0]["captured_at"], 1062.);
    assert_eq!(s.battles[0]["species_hint"], "恶魔狼");
    assert_eq!(s.battles[0]["units"][0]["hp"], 288);
    assert_eq!(s.wild_captures.len(), 2);
}

#[test]
fn old_gid_is_refreshed_silently_even_after_entering_another_battle() {
    let mut s = new_state();
    s.capture_outside_enabled = true;
    s.handle(&wolf_encounter("enter", 1000.), 1000.);
    s.handle(&wolf_capture(1001.), 1001.);
    s.handle(&wolf_encounter("end", 1002.), 1002.);
    let capture = s.battles[0].clone();
    s.handle(&wolf_encounter("enter", 1000.), 1002.5);
    assert_eq!(
        s.battles[0], capture,
        "a duplicated enter cannot restore an ended battle"
    );
    s.handle(&dice_enter(1003., 6, 1003000), 1003.);
    let current = s.battles[0].clone();
    let before = (s.seq, s.capture_event_seq, s.popup_seq);
    let changed =
        json!({"kind":"pet_changed","at":at_rfc(1004.),"event":{"pet":{"gid":10,"nature":30}}});
    s.handle(&changed, 1004.);
    s.normalize_loaded(1004.);
    assert_eq!(s.battles[0], current);
    let old = &s.battles[1];
    assert_eq!(old["captured_at"], 1001.);
    assert_eq!(old["units"][0]["raw"]["nature"], 30);
    assert_eq!(old["caught"]["bonus_stats"], json!(["物攻"]));
    assert_eq!(old["caught"]["pet"]["medal_ids"], json!([1010]));
    assert_eq!(old["caught"]["ts"], capture["caught"]["ts"]);
    assert_eq!(old["popup_seq"], capture["popup_seq"]);
    s.handle(&wolf_capture(1005.), 1005.);
    s.handle(&wolf_encounter("enter", 1000.), 1005.);
    assert_eq!((s.seq, s.capture_event_seq, s.popup_seq), before);
    assert!(s.wild_captures.is_empty());
    assert_eq!(s.battles[0], current);
    assert_eq!(s.battles[1]["captured_at"], 1001.);
}

#[test]
fn actual_dice_times_percentages_and_unknown_voice_are_not_reinterpreted() {
    // Synthetic timestamps preserve the delayed wrappers and shared atMs.
    let mut s = new_state();
    let at = 10_000.125;
    let ms = (at * 1000.) as i64;
    let mut enter = dice_enter(at, 1, ms);
    enter["event"]["body"] = json!({"petName":"龙棋士","form":9006,"guess":[3011],
        "nature":30,"natureName":"踏实","voice":-100,"voiceKnown":false});
    s.handle(&enter, at);
    assert!(s.battles[0]["units"][0]["raw"]["voice"].is_null());
    assert!(s.battles[0]["shield_break"]["voice"].is_null());
    let mut reveal = dice_reveal(at + 7.375, ms);
    reveal["event"]["body"] = json!({"petName":"恶魔狼","form":3011,"nature":30,"natureName":"踏实",
        "height":170,"heightPct":83.015625,"weight":90000,"weightPct":81.0625,"voice":4,"voiceKnown":true});
    s.handle(&reveal, at + 7.375);
    let raw = &s.battles[0]["units"][0]["raw"];
    assert_eq!(raw["nature_name"], "踏实");
    assert_eq!(raw["height_pct"], 83.015625);
    assert_eq!(raw["weight_pct"], 81.0625);
    assert_eq!(raw["voice"], 4);
    s.handle(&dice_settle(at + 7.4, ms - 30_000), at + 7.4);
    s.handle(&dice_settle(at - 15., ms - 30_000), at + 8.);
    assert!(s.active.is_some() && s.longqi_active);
    assert_eq!(s.battles[0]["settled"], false);
    s.handle(&dice_settle(at + 18.625, ms), at + 18.625);
    assert!(s.active.is_none());
    assert_eq!(s.battles[0]["settled"], true);
    assert!((s.battles[0]["ended_at"].as_f64().unwrap() - at - 18.625).abs() < 0.002);
}

#[test]
fn missing_dice_reveal_can_match_guess_and_never_stamps_the_shell_as_captured() {
    let mut s = new_state();
    s.capture_outside_enabled = true;
    s.handle(&dice_enter(1200., 1, 1200000), 1200.);
    s.handle(&wolf_capture(1201.), 1201.);
    assert_eq!(s.wild_captures.len(), 1);
    assert!(s.battles[0]["caught"].is_null());
    let acquired = json!({"kind":"pet_acquired","at":at_rfc(1202.),"event":{"pet":{"gid":42,
        "base_conf_id":3398,"height":15,"weight":464,"voice":-89}}});
    s.handle(&acquired, 1202.);
    assert_eq!(s.battles[0]["captured_in_longqi"], true);
    assert_eq!(s.battles[0]["species_hint"], "星尘虫");
    assert_eq!(s.battles[0]["species_candidates"], json!([]));
    assert_eq!(s.battles[0]["units"][0]["raw"]["base_conf_id"], 3398);
    s.handle(&dice_reveal(1203., 1200000), 1203.);
    assert_eq!(s.battles[0]["pet_state"], "caught");
    s.handle(&dice_enter(1204., 2, 1204000), 1204.);
    s.handle(&dice_enter(1200., 1, 1200000), 1204.5);
    s.handle(&dice_settle(1205., 1200000), 1205.);
    assert_eq!(s.battles.len(), 2);
    assert_eq!(s.battles[0]["settled"], false);
    assert!(s.battles[0]["caught"].is_null());
}

#[test]
fn existing_wild_gid_never_claims_a_new_encounter_when_replayed() {
    let mut s = new_state();
    s.capture_outside_enabled = true;
    s.handle(&wolf_capture(2000.), 2000.);
    s.handle(&wolf_encounter("enter", 2001.), 2001.);
    s.handle(&wolf_capture(2002.), 2002.);
    s.capture_outside_enabled = false;
    s.handle(
        &json!({"kind":"pet_changed","event":{"pet":{"gid":10,"nature":21}}}),
        2003.,
    );
    assert_eq!(s.wild_captures.len(), 1);
    assert_eq!(s.wild_captures[0]["captured_at"], 2000.);
    assert_eq!(s.wild_captures[0]["units"][0]["raw"]["nature"], 21);
    assert_eq!(s.wild_captures[0]["capture_event_seq"], 1);
    assert_eq!(s.capture_event_seq, 1);
    assert!(s.battles[0]["caught"].is_null());
}
