#![recursion_limit = "256"]
//! Loopback API and persistence for the native dashboard and overlay.
use battle_core::{event_at, State};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use store::Store;
use tiny_http::{Header, Response, Server};
use toolbox_client::{parse_sse_chunk, Client};
mod policy;
mod poll;
mod portraits;
mod presenter;
mod retention;
mod watch;
use policy::RuntimeSettings;
use watch::{evaluate_config as evaluate_watch, WatchConfig};

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

fn make_control_token() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("system randomness required for board controls");
    format!("{:032x}", u128::from_le_bytes(bytes))
}

fn shadow_log(path: &Path, msg: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(
            f,
            "{} {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            msg
        );
    }
}

#[derive(Default, Clone)]
struct Tables {
    portraits: portraits::Portraits,
    natures: HashMap<i64, String>,
    effects: HashMap<i64, (String, String)>,
    pet_names: HashMap<String, String>,
    wild_names: HashMap<i64, String>,
    bloods: HashMap<i64, String>,
    blood_icons: HashMap<i64, String>,
    types: HashMap<i64, String>,
    blood_types: HashMap<i64, i64>,
    medal_icons_by_name: HashMap<String, String>,
    medal_names_by_id: HashMap<i64, String>,
    medal_icons_by_id: HashMap<i64, String>,
    elements: HashMap<i64, Vec<i64>>,
    ranges: HashMap<i64, (f64, f64, f64, f64)>,
    range_by_name: HashMap<String, (f64, f64, f64, f64)>,
}
fn load_tables(cfg: &Path) -> Tables {
    let mut t = Tables::default();
    if let Ok(s) = std::fs::read_to_string(cfg.join("nature.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (k, name) in o {
                    if let (Ok(id), Some(n)) = (k.parse::<i64>(), name.as_str()) {
                        t.natures.insert(id, n.to_string());
                    }
                }
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(cfg.join("nature_effect.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                let idx = |i: i64| -> Option<&'static str> {
                    match i {
                        1 => Some("生命"),
                        2 => Some("物攻"),
                        3 => Some("魔攻"),
                        4 => Some("物防"),
                        5 => Some("魔防"),
                        6 => Some("速度"),
                        _ => None,
                    }
                };
                for (k, e) in o {
                    let p = e.get("pos").and_then(Value::as_i64).and_then(idx);
                    let n = e.get("neg").and_then(Value::as_i64).and_then(idx);
                    if let (Ok(id), Some(p), Some(n)) = (k.parse::<i64>(), p, n) {
                        t.effects.insert(id, (p.to_string(), n.to_string()));
                    }
                }
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(cfg.join("petbase.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (k, e) in o {
                    if let Some(n) = e.get("n").and_then(Value::as_str) {
                        t.pet_names.insert(k.clone(), n.to_string());
                    }
                    if let Ok(id) = k.parse::<i64>() {
                        if let Some(els) = e.get("el").and_then(Value::as_array) {
                            t.elements
                                .insert(id, els.iter().filter_map(Value::as_i64).collect());
                        }
                    }
                    let g = |name: &str| e.get(name).and_then(Value::as_f64);
                    if let (Ok(id), Some(hl), Some(hh), Some(wl), Some(wh)) =
                        (k.parse::<i64>(), g("hl"), g("hh"), g("wl"), g("wh"))
                    {
                        let rng = (hl / 100.0, hh / 100.0, wl / 1000.0, wh / 1000.0);
                        t.ranges.insert(id, rng);
                        if let Some(n) = e.get("n").and_then(Value::as_str) {
                            t.range_by_name.insert(n.to_string(), rng);
                        }
                    }
                }
            }
        }
    }
    // The toolbox web Pokédex is the display-name authority; petbase above is fallback.
    battle_core::apply_handbook_names(cfg, &mut t.pet_names);
    for (id, name) in &t.pet_names {
        if let Ok(numeric) = id.parse::<i64>() {
            if let Some(range) = t.ranges.get(&numeric).copied() {
                t.range_by_name.insert(name.clone(), range);
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(learned_path(cfg)) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (k, name) in o {
                    if let (Ok(id), Some(n)) = (k.parse::<i64>(), name.as_str()) {
                        t.wild_names.insert(id, n.to_string());
                    }
                }
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(cfg.join("blood_names.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (k, name) in o {
                    if let (Ok(id), Some(n)) = (k.parse::<i64>(), name.as_str()) {
                        t.bloods.insert(id, n.to_string());
                    }
                }
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(cfg.join("blood_icons.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (k, img) in o {
                    if let (Ok(id), Some(n)) = (k.parse::<i64>(), img.as_str()) {
                        t.blood_icons.insert(id, format!("icons/blood/{}.webp", n));
                    }
                }
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(cfg.join("blood_types.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (k, dam) in o {
                    if let (Ok(bid), Some(d)) = (k.parse::<i64>(), dam.as_i64()) {
                        t.blood_types.insert(bid, d);
                        if !t.types.contains_key(&d) {
                            if let Some(n) = t.bloods.get(&bid) {
                                t.types.insert(d, n.clone());
                            }
                        }
                    }
                }
            }
        }
    }
    t.types.entry(1).or_insert_with(|| "普通".to_string());
    let mut medal_icons: HashMap<String, String> = HashMap::new();
    if let Ok(s) = std::fs::read_to_string(cfg.join("medal_icons.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (k, img) in o {
                    if let Some(n) = img.as_str() {
                        medal_icons.insert(k.clone(), n.to_string());
                    }
                }
            }
        }
    }
    if let Ok(s) = std::fs::read_to_string(cfg.join("medal.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            if let Some(o) = v.as_object() {
                for (id, m) in o {
                    if let Some(name) = m.get("name").and_then(Value::as_str) {
                        let icon = medal_icons
                            .get(id)
                            .map(|img| format!("icons/medal/{}.webp", img));
                        if let Some(ic) = &icon {
                            t.medal_icons_by_name.insert(name.to_string(), ic.clone());
                        }
                        if let Ok(num) = id.parse::<i64>() {
                            t.medal_names_by_id.insert(num, name.to_string());
                            if let Some(ic) = icon {
                                t.medal_icons_by_id.insert(num, ic);
                            }
                        }
                    }
                }
            }
        }
    }
    t
}

fn learned_path(cfg: &Path) -> PathBuf {
    let local = cfg.join("petbase_learned.json");
    if !local.is_file() && cfg.ends_with("提取记录/config/tables") {
        cfg.join("..").join("..").join("petbase_learned.json")
    } else {
        local
    }
}
fn raw_of(b: &Value) -> Option<&Value> {
    b.get("units")?.as_array()?.first()?.get("raw")
}
fn species_of(b: &Value, tables: &Tables) -> String {
    if let Some(r) = raw_of(b) {
        // The numeric form id is authoritative. Wire names may be nicknames,
        // localized aliases, or stale labels after game updates.
        if let Some(n) = r
            .get("base_conf_id")
            .and_then(Value::as_i64)
            .and_then(|i| tables.pet_names.get(&i.to_string()))
        {
            return n.clone();
        }
        if let Some(n) = r.get("species_name").and_then(Value::as_str) {
            if !n.is_empty() {
                return n.to_string();
            }
        }
        if let Some(n) = r.get("name").and_then(Value::as_str) {
            if !n.is_empty() {
                return n.to_string();
            }
        }
        if let Some(n) = r
            .get("base_conf_id")
            .and_then(Value::as_i64)
            .map(|i| i.to_string())
        {
            return n;
        }
    }
    b.get("species_hint")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn nature_info(b: &Value, raw: &Value, tables: &Tables) -> (Value, Value, Value) {
    let id = raw
        .get("nature")
        .and_then(|n| n.as_i64().or_else(|| n.as_str()?.parse().ok()));
    let uncaught_pve = !b["caught"].is_object()
        && (b["battle_kind"] == "pve"
            || (b["battle_kind"].is_null()
                && b["id"].as_str().is_some_and(|id| id.starts_with("v3-pve-"))));
    let placeholder = uncaught_pve && (id == Some(30) || id.is_none());
    let id = id.filter(|_| !placeholder);
    let name = id
        .and_then(|n| tables.natures.get(&n).map(String::as_str))
        .or_else(|| {
            raw["nature_name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !(placeholder && *s == "踏实"))
        });
    let effect = id.and_then(|n| tables.effects.get(&n));
    (
        json!(name),
        json!(effect.map(|e| &e.0)),
        json!(effect.map(|e| &e.1)),
    )
}

fn enrich_detail(mut b: Value, tables: &Tables) -> Value {
    let species = species_of(&b, tables);
    let (nm, up, dn) = nature_info(&b, raw_of(&b).unwrap_or(&Value::Null), tables);
    if let Some(obj) = b.as_object_mut() {
        obj.insert("species".into(), json!(species));
        if let Some(unit) = obj
            .get_mut("units")
            .and_then(Value::as_array_mut)
            .and_then(|a| a.first_mut())
        {
            if let Some(raw) = unit.get_mut("raw").and_then(Value::as_object_mut) {
                raw.insert("species_name".into(), json!(species));
                let effs = match (up.as_str(), dn.as_str()) {
                    (Some(u), Some(d)) => json!(format!("{u}↑ {d}↓")),
                    _ => Value::Null,
                };
                raw.insert("nature_name".into(), nm);
                raw.insert("nature_up".into(), up);
                raw.insert("nature_down".into(), dn);
                raw.insert("nature_effect".into(), effs);
            }
        }
    }
    b
}

fn voice_value(raw: &Value) -> Option<i64> {
    let v = raw.get("voice")?;
    if let Some(i) = v.as_i64() {
        return Some(i);
    }
    v.as_u64().map(|u| (u as i128 - (1i128 << 64)) as i64)
}
fn raw_i64(raw: &Value, k: &str) -> Option<i64> {
    let v = raw.get(k)?;
    v.as_i64()
        .or_else(|| v.as_u64().map(|u| u as i64))
        .or_else(|| v.as_f64().map(|f| f as i64))
}
fn round_to(x: f64, digits: i32) -> f64 {
    let m = 10f64.powi(digits);
    (x * m).round() / m
}
fn mutation_tag_list(b: &Value) -> Vec<Value> {
    let sb = b
        .get("shield_break")
        .and_then(Value::as_object)
        .filter(|o| !o.is_empty());
    let pred = b.get("mutation_pred").and_then(Value::as_object);
    let flag_keys = [
        "shiny",
        "colorful",
        "shiny_colorful",
        "fantastic",
        "nightmare",
        "pollution",
        "mixblood",
        "hybrid",
    ];
    let has_any_flag = |o: &serde_json::Map<String, Value>| {
        flag_keys
            .iter()
            .any(|k| o.get(*k).and_then(Value::as_bool) == Some(true))
    };
    let sb_has_flags = sb.map(has_any_flag).unwrap_or(false);
    let src = if sb_has_flags { sb } else { pred };
    let flag = |k: &str| {
        src.and_then(|o| o.get(k))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let mut shiny = flag("shiny");
    let mut colorful = flag("colorful");
    let mut nightmare = flag("nightmare")
        || src
            .and_then(|o| o.get("pollution"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
    let mut fantastic = flag("fantastic");
    let mut mixblood = flag("mixblood") || flag("hybrid");
    if !(shiny || colorful || nightmare || fantastic || mixblood || flag("shiny_colorful")) {
        if let Some(tag) = b
            .get("presume")
            .and_then(|p| p.get("tag"))
            .and_then(Value::as_str)
        {
            if tag.contains("异色") {
                shiny = true;
            }
            if tag.contains("炫彩") || tag.contains("七彩") {
                colorful = true;
            }
            if tag.contains("混血") {
                mixblood = true;
            }
            if tag.contains("奇异") || tag.contains("极品") {
                fantastic = true;
            }
            if tag.contains("污染") || tag.contains("梦魇") {
                nightmare = true;
            }
        }
    }
    let shiny_colorful = flag("shiny_colorful") || (shiny && colorful);
    if shiny && colorful {
        shiny = false;
        colorful = false;
    }
    let exact = sb_has_flags;
    let entries = [
        (
            "shiny",
            "异色",
            "#ff7ad9",
            Some("icons/static/img_yisetubian_png.webp"),
            shiny,
        ),
        (
            "colorful",
            "炫彩",
            "#7ad3ff",
            Some("icons/static/img_bolitubian_png.webp"),
            colorful,
        ),
        (
            "shiny_colorful",
            "异色炫彩",
            "#ffb0f0",
            Some("icons/static/img_yisexuancai_png.webp"),
            shiny_colorful,
        ),
        (
            "fantastic",
            "奇异",
            "#8fe3d8",
            Some("icons/blood/img_qiyi_png.webp"),
            fantastic,
        ),
        (
            "nightmare",
            "污染",
            "#b06cff",
            Some("icons/blood/img_wuran_png.webp"),
            nightmare,
        ),
        ("mixblood", "混血", "#ffb454", None, mixblood),
    ];
    entries
        .into_iter()
        .filter(|e| e.4)
        .map(|e| json!({"key": e.0, "name": e.1, "color": e.2, "icon": e.3, "exact": exact}))
        .collect()
}

fn merge_detail_derived(detail: &mut Value, slim: &Value, tables: &Tables) {
    let reveal_base = detail
        .get("shield_break")
        .and_then(|x| x.get("base_conf_id"))
        .and_then(Value::as_i64)
        .or_else(|| {
            detail
                .get("caught")
                .and_then(|c| c.get("pet"))
                .and_then(|x| x.get("base_conf_id"))
                .and_then(Value::as_i64)
        })
        .or_else(|| {
            detail
                .get("units")
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(|u| u.get("raw"))
                .and_then(|r| r.get("base_conf_id"))
                .and_then(Value::as_i64)
        });
    let mut els: Vec<i64> = reveal_base
        .and_then(|id| tables.elements.get(&id).cloned())
        .or_else(|| {
            raw_of(detail)?
                .get("elements")?
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
        })
        .unwrap_or_default();
    els.retain(|e| *e != 1);
    if els.len() > 1 {
        els.retain(|e| *e != 2);
    }
    if els.is_empty() {
        let bid = detail
            .get("units")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|u| u.get("raw"))
            .and_then(|r| r.get("blood_id"))
            .and_then(Value::as_i64);
        if let Some(d) = bid.and_then(|b| tables.blood_types.get(&b)) {
            els.push(*d);
        }
    }
    let elements_val = json!(els);
    let Some(dobj) = detail.as_object_mut() else {
        return;
    };
    dobj.insert("blood_name".into(), Value::Null);
    for k in ["blood_text", "dice_text", "mutation_tags", "dice"] {
        if let Some(v) = slim.get(k) {
            dobj.insert(k.to_string(), v.clone());
        }
    }
    let Some(unit) = dobj
        .get_mut("units")
        .and_then(Value::as_array_mut)
        .and_then(|a| a.first_mut())
    else {
        return;
    };
    let Some(raw) = unit.get_mut("raw").and_then(Value::as_object_mut) else {
        return;
    };
    let c = |k: &str| slim.get(k).cloned().unwrap_or(Value::Null);
    raw.insert("blood_name".into(), c("blood_name"));
    raw.insert("elements".into(), elements_val);
    raw.insert("blood_icon".into(), c("blood_icon"));
    raw.insert("head_icon".into(), c("head_icon"));
    raw.insert("gender_text".into(), c("gender_text"));
    raw.insert("type_names".into(), c("types"));
    raw.insert("type_icons".into(), c("type_icons"));
    raw.insert("height_pct".into(), c("height_pct"));
    raw.insert("weight_pct".into(), c("weight_pct"));
    raw.insert("voice_pct".into(), c("voice_pct"));
    raw.insert("species_kind".into(), c("kind"));
    raw.insert("species_candidates".into(), c("candidates"));
    raw.insert("mutation_tags".into(), c("mutation_tags"));
    raw.insert("medal_icons".into(), c("medals"));
    raw.insert("medal_items".into(), c("medal_items"));
    raw.insert(
        "icon_ready".into(),
        json!(
            slim.get("head_icon")
                .and_then(Value::as_str)
                .map(|x| !x.is_empty())
                .unwrap_or(false)
                || slim
                    .get("type_icons")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false)
        ),
    );
    raw.insert("boss".into(), json!(false));
    raw.insert("size_pct".into(), Value::Null);
    raw.insert(
        "height_m".into(),
        slim.get("height")
            .and_then(Value::as_i64)
            .map(|x| json!(round_to(x as f64 / 100.0, 2)))
            .unwrap_or(Value::Null),
    );
    raw.insert(
        "weight_kg".into(),
        slim.get("weight")
            .and_then(Value::as_i64)
            .map(|x| json!(round_to(x as f64 / 1000.0, 3)))
            .unwrap_or(Value::Null),
    );
    raw.insert("medals".into(), c("medal_items"));
    if let Some(id) = raw.get("base_conf_id").and_then(Value::as_i64) {
        if let Some((hmin, hmax, wmin, wmax)) = tables.ranges.get(&id) {
            raw.insert(
                "range".into(),
                json!({"height_m": [hmin, hmax], "weight_kg": [wmin, wmax]}),
            );
        }
    }
    raw.insert("medal_note".into(), json!("体型奖牌看体重百分位（大块头 ≥98%、小不点 ≤2%，并要求身高百分位同向），声音奖牌看 voice 百分位 (voice+100)/2（≥98 婉转声 = voice≥96，≤2 粗嗓门 = voice≤-96）；完美无瑕按天分+三项加成推算，进战包里没有。"));
}

/// Resolve every medal a captured pet carries: explicit items first, then medal_ids / wear_medal.
/// Uses the full 67-entry medal catalog (includes 完美无瑕 1010, time-of-day 1027-1030, regions 1005/1006/1036, etc.).
fn captured_medal_items(caught: Option<&Value>, tables: &Tables) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut add = |id: Option<i64>, raw_name: Option<&str>, raw_icon: Option<&str>| {
        let id = id.filter(|i| *i > 0);
        let name = raw_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| id.and_then(|i| tables.medal_names_by_id.get(&i).cloned()));
        let mut icon = raw_icon.map(str::trim).filter(|s| !s.is_empty()).map(|s| {
            if s.starts_with("icons/") {
                s.to_string()
            } else if s.starts_with("medal/") {
                format!("icons/{s}")
            } else if s.ends_with(".webp") {
                format!("icons/medal/{}", s)
            } else {
                s.to_string()
            }
        });
        if icon.is_none() {
            icon = id.and_then(|i| tables.medal_icons_by_id.get(&i).cloned());
        }
        if icon.is_none() && id.is_none() {
            icon = name
                .as_ref()
                .and_then(|n| tables.medal_icons_by_name.get(n).cloned());
        }
        if name.is_none() && icon.is_none() && id.is_none() {
            return;
        }
        // Distinct IDs may have the same name or art. A less complete copy of
        // the same item is allowed to fill blanks, never displace another ID.
        if let Some(previous) = out.iter_mut().find(|m| {
            if let (Some(a), Some(b)) = (id, m["id"].as_i64()) {
                return a == b;
            }
            let same_name = name.as_deref().is_some_and(|n| m["name"] == n);
            let same_icon = icon.as_deref().is_some_and(|ic| m["icon"] == ic);
            (same_name && (same_icon || m["icon"].is_null() || icon.is_none()))
                || (same_icon && (m["name"].is_null() || name.is_none()))
        }) {
            if previous["id"].is_null() {
                previous["id"] = json!(id);
            }
            if previous["name"].is_null() {
                previous["name"] = json!(name);
            }
            if previous["icon"].is_null() {
                previous["icon"] = json!(icon);
            }
            return;
        }
        out.push(json!({"id": id, "name": name, "icon": icon}));
    };
    let mut scan_items = |items: Option<&Value>| {
        if let Some(items) = items {
            for m in items
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_else(|| std::slice::from_ref(items))
            {
                let id = m.get("id").and_then(|x| {
                    x.as_i64()
                        .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
                });
                add(
                    id,
                    m.get("name").and_then(Value::as_str),
                    m.get("icon").and_then(Value::as_str),
                );
            }
        }
    };
    let pet = caught.and_then(|c| c.get("pet"));
    scan_items(caught.and_then(|c| c.get("medal_items")));
    scan_items(pet.and_then(|p| p.get("medal_items")));
    if let Some(p) = pet {
        if let Some(ids) = p.get("medal_ids").and_then(Value::as_array) {
            for id in ids {
                if let Some(i) = id
                    .as_i64()
                    .or_else(|| id.as_str().and_then(|s| s.parse().ok()))
                {
                    add(Some(i), None, None);
                }
            }
        }
        if let Some(i) = p.get("wear_medal").and_then(|x| {
            x.as_i64()
                .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
        }) {
            add(Some(i), None, None);
        }
    }
    out
}

fn slim_battle(b: &Value, tables: &Tables) -> Value {
    let raw = raw_of(b).unwrap_or(&Value::Null);
    let unit0 = b
        .get("units")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .unwrap_or(&Value::Null);
    let species = species_of(b, tables);
    let (nat_name, up, dn) = nature_info(b, raw, tables);
    let boolv = |k: &str| b.get(k).and_then(Value::as_bool).unwrap_or(false);
    let gender_sym = match raw.get("gender").and_then(Value::as_i64) {
        Some(1) => "♂".to_string(),
        Some(2) => "♀".to_string(),
        _ => "?".to_string(),
    };
    let blood_id = raw_i64(raw, "blood_id");
    let blood_name = raw
        .get("blood_name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| blood_id.and_then(|id| tables.bloods.get(&id).cloned()))
        .unwrap_or_default();
    let blood_text = if blood_name.is_empty() || blood_name == "普通" {
        String::new()
    } else {
        format!("血脉 {}", blood_name)
    };
    let reveal_base = b
        .get("shield_break")
        .and_then(|x| x.get("base_conf_id"))
        .and_then(Value::as_i64)
        .or_else(|| {
            b.get("caught")
                .and_then(|c| c.get("pet"))
                .and_then(|x| x.get("base_conf_id"))
                .and_then(Value::as_i64)
        })
        .or_else(|| raw_i64(raw, "base_conf_id"));
    let els: Vec<i64> = reveal_base
        .and_then(|id| tables.elements.get(&id).cloned())
        .or_else(|| {
            raw.get("elements")?
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
        })
        .unwrap_or_default();
    let mut els2: Vec<i64> = els.into_iter().filter(|e| *e != 1).collect();
    if els2.len() > 1 {
        els2.retain(|e| *e != 2);
    }
    if els2.is_empty() {
        if let Some(bid) = raw_i64(raw, "blood_id").or_else(|| {
            b.get("shield_break")
                .and_then(|x| x.get("blood_id"))
                .and_then(Value::as_i64)
        }) {
            if let Some(dam) = tables.blood_types.get(&bid) {
                els2.push(*dam);
            }
        }
    }
    let type_names: Vec<String> = els2
        .iter()
        .filter_map(|e| tables.types.get(e).cloned())
        .collect();
    let type_icons: Vec<String> = els2
        .iter()
        .filter(|e| tables.types.contains_key(e))
        .map(|e| format!("icons/filter/ui_icon_species_{:02}_png.webp", e))
        .collect();
    let mut height_pct: Value = Value::Null;
    let mut weight_pct: Value = Value::Null;
    let mut voice_pct: Value = Value::Null;
    let size_range = raw_i64(raw, "base_conf_id")
        .and_then(|id| tables.ranges.get(&id))
        .or_else(|| {
            let cands = b
                .get("species_candidates")
                .or_else(|| raw.get("species_candidates"))
                .and_then(Value::as_array)?;
            if cands.len() != 1 {
                return None;
            }
            let name = cands.first()?.as_str()?;
            tables.range_by_name.get(name)
        });
    if let Some((hmin, hmax, wmin, wmax)) = size_range {
        if let (Some(h), Some(w)) = (raw_i64(raw, "height"), raw_i64(raw, "weight")) {
            let hp = (h as f64 / 100.0 - hmin) / (hmax - hmin) * 100.0;
            let wp = (w as f64 / 1000.0 - wmin) / (wmax - wmin) * 100.0;
            if (-1.0..=101.0).contains(&hp) && (-1.0..=101.0).contains(&wp) {
                height_pct = json!(round_to(hp, 2));
                weight_pct = json!(round_to(wp, 2));
            } else {
                height_pct = Value::Null;
                weight_pct = Value::Null;
            }
        }
    }
    for (key, pct) in [
        ("height_pct", &mut height_pct),
        ("weight_pct", &mut weight_pct),
    ] {
        if pct.is_null() {
            if let Some(v) = raw[key].as_f64().filter(|v| (0.0..=100.0).contains(v)) {
                *pct = json!(round_to(v, 2));
            }
        }
    }
    if let Some(v) = voice_value(raw) {
        voice_pct = json!(round_to((v as f64 + 100.0) / 2.0, 1));
    }
    let from_lq = boolv("captured_in_longqi");
    let dice_text = b
        .get("dice")
        .and_then(Value::as_object)
        .and_then(|d| d.get("drop"))
        .and_then(|x| x.as_bool())
        .map(|x| if x { "掉骰" } else { "不掉骰" })
        .unwrap_or("");
    let candidates = b
        .get("species_candidates")
        .cloned()
        .unwrap_or_else(|| json!([]));
    let blood_icon = blood_id
        .and_then(|id| tables.blood_icons.get(&id).cloned())
        .unwrap_or_default();
    let caught = b.get("caught");
    let mut bonus: Vec<Value> = caught
        .and_then(|c| c.get("bonus_stats"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if bonus.is_empty() {
        if let Some(stats) = raw.get("stat_list").and_then(Value::as_array) {
            for it in stats {
                if it.get("bonus").and_then(Value::as_bool) == Some(true) {
                    if let Some(n) = it.get("name") {
                        bonus.push(n.clone());
                    }
                }
            }
        }
    }
    let mut bonus_vals = serde_json::Map::new();
    for stats in [
        caught
            .and_then(|c| c.get("pet"))
            .and_then(|p| p.get("stat_list"))
            .and_then(Value::as_array),
        raw.get("stat_list").and_then(Value::as_array),
    ]
    .into_iter()
    .flatten()
    {
        for it in stats {
            let talent = it
                .get("talent")
                .and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
                })
                .map(|t| {
                    let scaled = if t > 10.0 { t / 6.0 } else { t };
                    scaled.clamp(0.0, 10.0).round() as i64
                })
                .unwrap_or(0);
            if let Some(n) = it.get("name").and_then(Value::as_str) {
                if talent > 0 {
                    bonus_vals.entry(n.to_string()).or_insert(json!(talent));
                }
            }
        }
    }
    // Live pet_acquired/pet_changed may only expose pet.attributes (hp/attack/defense/spAttack/spDefense/speed).
    if let Some(attrs) = caught
        .and_then(|c| c.get("pet"))
        .and_then(|p| p.get("attributes"))
        .and_then(Value::as_object)
    {
        for (key, val) in attrs {
            let name = match key.as_str() {
                "hp" => "生命",
                "attack" => "物攻",
                "defense" => "物防",
                "spAttack" => "魔攻",
                "spDefense" => "魔防",
                "speed" => "速度",
                _ => continue,
            };
            let raw_talent = val
                .get("talent")
                .or_else(|| val.get("talent_rank"))
                .and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
                })
                .unwrap_or(0.0);
            let scaled = if raw_talent > 10.0 {
                raw_talent / 6.0
            } else {
                raw_talent
            };
            let talent = scaled.clamp(0.0, 10.0).round() as i64;
            if talent > 0 {
                if !bonus.iter().any(|x| x.as_str() == Some(name)) {
                    bonus.push(json!(name));
                }
                bonus_vals.entry(name.to_string()).or_insert(json!(talent));
            }
        }
    }
    let mut medal_items = captured_medal_items(caught, tables);
    let mut medals: Vec<Value> = Vec::new();
    if let Some(wp) = weight_pct.as_f64() {
        let hp = height_pct.as_f64();
        if wp >= 98.0 && hp.map(|h| h >= 98.0).unwrap_or(true) {
            medals.push(json!({"name":"大块头","by":"体型百分位 98~100%","conf":0.95}));
        } else if wp <= 2.0 && hp.map(|h| h <= 2.0).unwrap_or(true) {
            medals.push(json!({"name":"小不点","by":"体型百分位 0~2%","conf":0.95}));
        }
    }
    if let Some(v) = voice_value(raw) {
        let vp = (v as f64 + 100.0) / 2.0;
        if vp >= 98.0 {
            medals.push(json!({"name":"婉转声","by":"声音百分位 ≥98","conf":1.0}));
        } else if vp <= 2.0 {
            medals.push(json!({"name":"粗嗓门","by":"声音百分位 ≤2","conf":1.0}));
        }
    }
    for mut m in medals {
        if !medal_items.iter().any(|known| known["name"] == m["name"]) {
            let n = m["name"].as_str().unwrap_or_default();
            m["icon"] = json!(tables.medal_icons_by_name.get(n));
            medal_items.push(m);
        }
    }
    // Both clients consume parallel string arrays. A JSON null would be
    // skipped by their string iterators and shift every following medal.
    let (medal_names, medal_icon_paths): (Vec<String>, Vec<&str>) = medal_items
        .iter()
        .map(|m| {
            let name = m["name"].as_str().map(str::to_owned).unwrap_or_else(|| {
                m["id"]
                    .as_i64()
                    .map(|id| format!("奖牌 {id}"))
                    .unwrap_or_else(|| "奖牌".into())
            });
            (name, m["icon"].as_str().unwrap_or_default())
        })
        .unzip();
    let raw_name_clean: Value = match raw.get("name").and_then(Value::as_str) {
        Some(n)
            if !n.trim().is_empty()
                && n.chars().count() <= 12
                && n.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) =>
        {
            json!(n.trim())
        }
        _ => Value::Null,
    };
    let reveal_for_kind = b
        .get("shield_break")
        .and_then(|x| x.get("base_conf_id"))
        .and_then(Value::as_i64)
        .or_else(|| {
            b.get("caught")
                .and_then(|c| c.get("pet"))
                .and_then(|x| x.get("base_conf_id"))
                .and_then(Value::as_i64)
        })
        .or_else(|| {
            b.get("pet_data")
                .and_then(|x| x.get("base_conf_id"))
                .and_then(Value::as_i64)
        })
        .or_else(|| {
            b.get("presume")
                .and_then(|x| x.get("base_conf_id"))
                .and_then(Value::as_i64)
        })
        .or_else(|| raw_i64(raw, "base_conf_id"));
    let wild_species_name = |id: Option<i64>| -> Option<&str> {
        match id {
            Some(9006) | None => None,
            Some(x) => tables.wild_names.get(&x).map(String::as_str),
        }
    };
    let kind_value: Value = if wild_species_name(reveal_for_kind).is_some() {
        json!("exact")
    } else if b
        .get("species_hint")
        .and_then(Value::as_str)
        .map(|s| !s.is_empty())
        .unwrap_or(false)
    {
        json!("battle")
    } else if wild_species_name(raw_i64(raw, "base_conf_id")).is_some() {
        json!("exact")
    } else {
        Value::Null
    };
    let mutation_tags_value: Value = {
        let v = mutation_tag_list(b);
        if v.is_empty() {
            b.get("mutation_tags").cloned().unwrap_or_else(|| {
                raw.get("mutation_tags")
                    .cloned()
                    .unwrap_or_else(|| json!([]))
            })
        } else {
            Value::Array(v)
        }
    };
    let head_icon = raw_i64(raw, "base_conf_id")
        .or(reveal_base)
        .map(|id| tables.portraits.resolve(id))
        .unwrap_or_default();
    let caught_flag = b.get("caught").map(|x| x.is_object()).unwrap_or(false);
    let stored_state = b.get("pet_state").and_then(Value::as_str).unwrap_or("");
    let ev_kind = b.get("event_kind").and_then(Value::as_str).unwrap_or("");
    let pet_state = if caught_flag || stored_state == "caught" {
        "caught"
    } else if stored_state == "shield_broken"
        || ev_kind == "dice_reveal"
        || ev_kind == "dice_settle"
    {
        "shield_broken"
    } else if stored_state == "fighting" || boolv("in_battle") {
        "fighting"
    } else {
        "ended"
    };
    let state_label = match pet_state {
        "fighting" => "战斗中",
        "shield_broken" => "破盾",
        "caught" => "已捕捉",
        _ => "已结束",
    };
    json!({
        "id": b.get("id"), "ts": b.get("ts"), "rev": b.get("rev").and_then(Value::as_i64).unwrap_or(0),
        "pet_state": pet_state, "state_label": state_label,
        "species": species, "species_hint": b.get("species_hint"), "name": raw_name_clean, "kind": kind_value,
        "plain_len": b.get("plain_len").and_then(Value::as_i64).unwrap_or(0),
        "candidates": candidates, "gender_text": gender_sym, "blood_name": blood_name, "blood_text": blood_text,
        "types": type_names, "type_icons": type_icons, "height_pct": height_pct, "weight_pct": weight_pct, "voice_pct": voice_pct,
        "from_longqi": from_lq, "longqi_text": if from_lq { "龙棋士战斗" } else { "" }, "dice_text": dice_text, "head_icon": head_icon,
        "level": raw.get("level"), "nature": nat_name, "nature_up": up, "nature_down": dn,
        "height": raw.get("height"), "weight": raw.get("weight"), "voice": raw.get("voice"), "gender": gender_sym,
        "hp": unit0.get("hp"), "hp_max": unit0.get("hp_max"),
        "in_battle": boolv("in_battle"), "settled": boolv("settled"), "event_kind": b.get("event_kind"),
        "battle_kind": b.get("battle_kind"), "revealed": b.get("revealed"), "is_long": b.get("is_long"),
        "popup_seq": b.get("popup_seq"), "popup_trigger": b.get("popup_trigger"), "popup_at": b.get("popup_at"),
        "started_at": b.get("started_at"), "ended_at": b.get("ended_at"),
        "caught": b.get("caught").map(|x| !x.is_null()).unwrap_or(false),
        "captured_at": b.get("captured_at"), "capture_seq": b.get("capture_seq"), "outside_capture": boolv("outside_capture"),
        "captured_in_longqi": boolv("captured_in_longqi"), "species_candidates": b.get("species_candidates").cloned().unwrap_or_else(|| json!([])),
        "dice": b.get("dice"), "mutation_tags": mutation_tags_value,
        "dice_at_ms": b.get("dice_at_ms"), "blood_icon": blood_icon,
        "bonus": bonus, "bonus_vals": Value::Object(bonus_vals), "medal_items": medal_items, "medal_names": medal_names, "medals": medal_icon_paths, "reveal_tag": b.get("reveal_tag")
    })
}

#[derive(Default)]
struct App {
    core: State,
    connected: bool,
    last_recv: f64,
    last_error: Option<String>,
    last_error_at: f64,
    last_connected_at: f64,
    connect_attempts: u64,
    started_at: f64,
    events_seen: u64,
    core_events: u64,
    overlay_enabled: bool,
    overlay_auto_hide_secs: f64,
    settings: RuntimeSettings,
    presenter: presenter::OverlayPresenter,
    watch: WatchConfig,
    store: Option<Store>,
    /// Invalidates normalized rows on rule edits and full history replacements.
    history_generation: u64,
}
fn is_core_event(kind: &str) -> bool {
    matches!(
        kind,
        "pve_battle"
            | "dice_enter"
            | "dice_reveal"
            | "dice_settle"
            | "pet_acquired"
            | "pet_changed"
    )
}
fn upstream_ok(app: &App, now: f64) -> bool {
    app.connected && app.last_recv > 0.0 && now - app.last_recv <= 30.0
}

fn json_response(req: tiny_http::Request, body: Value, code: u16) {
    json_bytes(
        req,
        &serde_json::to_vec(&body).expect("serialize JSON response"),
        code,
    );
}

fn json_bytes(req: tiny_http::Request, bytes: &[u8], code: u16) {
    let hdr = Header::from_bytes(
        &b"Content-Type"[..],
        &b"application/json; charset=utf-8"[..],
    )
    .unwrap();
    let resp = Response::new(
        tiny_http::StatusCode(code),
        Vec::new(),
        bytes,
        Some(bytes.len()),
        None,
    )
    .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
    .with_header(hdr);
    let _ = req.respond(resp);
}

fn arg_val(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|x| x == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn config_dir(root: &Path) -> PathBuf {
    let native = root.join("resources/tables");
    let legacy = root.join("4-协议分析/提取记录/config/tables");
    if native.is_dir() || !legacy.is_dir() {
        native
    } else {
        legacy
    }
}

fn settings_file(root: &Path) -> PathBuf {
    let native = root.join(".runtime/settings.json");
    let legacy = root.join("3-战斗看板/settings.json");
    if native.is_file() || !legacy.is_file() {
        native
    } else {
        legacy
    }
}

fn icon_file(root: &Path, rel: &str) -> Option<PathBuf> {
    safe_rel_file(&root.join("resources/icons"), rel)
        .or_else(|| safe_rel_file(&root.join("3-战斗看板/icons"), rel))
}

fn art_file(root: &Path, images: &Value, id: &str) -> Option<PathBuf> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let art = root.join("resources/petart");
    safe_rel_file(&art, &format!("{id}.webp")).or_else(|| {
        let image = images.get(id)?;
        ["p", "ps"].into_iter().find_map(|key| {
            let name = image.get(key)?.as_str()?;
            let file = format!("JL_{name}.webp");
            safe_rel_file(&art, &file).or_else(|| icon_file(root, &format!("Pet256/{file}")))
        })
    })
}
fn root_dir(args: &[String]) -> PathBuf {
    if let Some(r) = arg_val(args, "--root") {
        return PathBuf::from(r);
    }
    if let Ok(r) = std::env::var("WORKPLACE_ROOT") {
        return PathBuf::from(r);
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn resync_from_python(shared: &Arc<Mutex<App>>, python_base: &str, log_path: &Path) {
    if python_base.trim().is_empty() {
        return;
    }
    let base = python_base.trim_end_matches('/');
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(1))
        .timeout_read(Duration::from_secs(3))
        .build();
    let fetch = |path: &str| -> Result<Value, String> {
        agent
            .get(&format!("{}{}", base, path))
            .call()
            .map_err(|e| e.to_string())
            .and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()))
    };
    let list = match fetch("/api/list") {
        Ok(v) => v,
        Err(e) => {
            shadow_log(
                log_path,
                &format!("resync skipped: Python 8787 unavailable: {}", e),
            );
            return;
        }
    };
    let py_ids: Vec<String> = list
        .get("battles")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|b| b.get("id").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if py_ids.is_empty() {
        shadow_log(log_path, "resync skipped: Python 8787 returned no battles");
        return;
    }
    let mut details = Vec::with_capacity(py_ids.len());
    for id in &py_ids {
        match fetch(&format!("/api/battle/{}", id)) {
            Ok(d) => details.push(d),
            Err(e) => {
                shadow_log(
                    log_path,
                    &format!(
                        "resync aborted, fetch failed id={} err={}; keeping existing state",
                        id, e
                    ),
                );
                return;
            }
        }
    }
    let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
    let old = a.core.battles.len();
    a.core.battles = details;
    a.history_generation += 1;
    let keep = a.core.keep;
    a.core.battles.truncate(keep);
    a.core.version += 1;
    let newlen = a.core.battles.len();
    shadow_log(
        log_path,
        &format!(
            "full resync from Python 8787: {} battles (was {})",
            newlen, old
        ),
    );
}
fn sse_loop(shared: Arc<Mutex<App>>, client: Client, python_base: String, log_path: PathBuf) {
    let mut backoff_secs: u64 = 2;
    loop {
        {
            let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
            a.connect_attempts += 1;
        }
        match client.stream() {
            Ok(mut reader) => {
                let mut buf: Vec<u8> = vec![];
                let now = now_secs();
                {
                    let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
                    a.connected = true;
                    a.last_recv = now;
                    a.last_error = None;
                    a.last_connected_at = now;
                }
                shadow_log(&log_path, &format!("SSE connected to {}", client.base()));
                resync_from_python(&shared, &python_base, &log_path);
                let mut saw_data = false;
                loop {
                    let mut chunk = [0u8; 65536];
                    match reader.read(&mut chunk) {
                        Ok(0) => {
                            let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
                            a.last_error = Some("stream closed".into());
                            a.last_error_at = now_secs();
                            break;
                        }
                        Ok(n) => {
                            saw_data = true;
                            let now = now_secs();
                            let handled =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    // Parse chunks without blocking HTTP requests. Apply the
                                    // small subset of relevant events in arrival order.
                                    let mut seen = 0;
                                    let mut events = Vec::new();
                                    parse_sse_chunk(&mut buf, &chunk[..n], |ev| {
                                        seen += 1;
                                        if ev
                                            .get("kind")
                                            .and_then(Value::as_str)
                                            .is_some_and(is_core_event)
                                        {
                                            events.push(ev);
                                        }
                                    });
                                    let mut app = shared.lock().unwrap_or_else(|e| e.into_inner());
                                    app.last_recv = now;
                                    app.events_seen += seen;
                                    for ev in events {
                                        app.core_events += 1;
                                        app.core.capture_outside_enabled =
                                            app.settings.capture_outside_enabled;
                                        app.core.handle(&ev, now);
                                        if let Some(st) = &app.store {
                                            let _ = st.append_event(&ev, now);
                                        }
                                    }
                                }));
                            if handled.is_err() {
                                shadow_log(
                                    &log_path,
                                    "SSE event handler panic caught; stream continues",
                                );
                            }
                        }
                        Err(e) => {
                            let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
                            a.last_error = Some(e.to_string());
                            a.last_error_at = now_secs();
                            break;
                        }
                    }
                }
                let err = {
                    let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
                    a.connected = false;
                    a.last_error
                        .clone()
                        .unwrap_or_else(|| "stream ended".into())
                };
                shadow_log(&log_path, &format!("SSE disconnected: {}", err));
                if saw_data {
                    backoff_secs = 2;
                } else {
                    backoff_secs = (backoff_secs * 2).min(15);
                }
            }
            Err(e) => {
                let mut a = shared.lock().unwrap_or_else(|e| e.into_inner());
                a.connected = false;
                a.last_error = Some(e.to_string());
                a.last_error_at = now_secs();
                shadow_log(&log_path, &format!("SSE connect failed: {}", e));
                backoff_secs = (backoff_secs * 2).min(15);
            }
        }
        shadow_log(&log_path, &format!("SSE retry in {}s", backoff_secs));
        thread::sleep(Duration::from_secs(backoff_secs));
    }
}
fn content_type_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "webp" => "image/webp",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "svg" => "image/svg+xml",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}
fn safe_rel_file(base: &Path, rel: &str) -> Option<PathBuf> {
    let mut cur = base.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains('\\') || part.contains(':') {
            return None;
        }
        cur.push(part);
    }
    if cur.is_file()
        && cur
            .canonicalize()
            .ok()?
            .starts_with(base.canonicalize().ok()?)
    {
        Some(cur)
    } else {
        None
    }
}
fn binary_response(req: tiny_http::Request, body: Vec<u8>, ctype: &str, code: u16, cache: bool) {
    let hdr = Header::from_bytes(&b"Content-Type"[..], ctype.as_bytes()).unwrap();
    let mut resp = Response::from_data(body)
        .with_status_code(code)
        .with_header(hdr);
    if cache {
        resp = resp
            .with_header(Header::from_bytes(&b"Cache-Control"[..], &b"max-age=86400"[..]).unwrap());
    } else {
        resp = resp.with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
    }
    let _ = req.respond(resp);
}

/// Run the server in its own process, using the launcher's command-line arguments.
pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = root_dir(&args);
    let cfg = config_dir(&root);
    let tables = Arc::new(Tables {
        portraits: portraits::Portraits::load(&root, &cfg),
        ..load_tables(&cfg)
    });
    let port: u16 = arg_val(&args, "--port")
        .and_then(|s| s.parse().ok())
        .unwrap_or(8787);
    let toolbox =
        arg_val(&args, "--toolbox").unwrap_or_else(|| "http://127.0.0.1:4939".to_string());
    let db_path = arg_val(&args, "--db").unwrap_or_else(|| {
        root.join(".runtime/rust-shadow.sqlite3")
            .to_string_lossy()
            .to_string()
    });
    let is_replay = arg_val(&args, "--replay").is_some();
    let runtime = root.join(".runtime");
    // Secure the endpoint before touching the history or starting any workers.
    let server = if is_replay {
        None
    } else {
        let addr = format!("127.0.0.1:{port}");
        let server = Server::http(&addr).unwrap_or_else(|e| {
            eprintln!("bind {addr} failed: {e}");
            std::process::exit(1);
        });
        std::fs::create_dir_all(&runtime).expect("create board data directory");
        Some(server)
    };
    let store = if is_replay {
        None
    } else {
        match Store::open(&db_path) {
            Ok(s) => Some(s),
            Err(e) => {
                eprintln!("store open failed: {}", e);
                None
            }
        }
    };
    let mut state = store
        .as_ref()
        .and_then(Store::load_latest)
        .unwrap_or_default();
    state.pet_names.clone_from(&tables.pet_names);
    state.natures.clone_from(&tables.natures);
    let now0 = now_secs();
    state.normalize_loaded(now0);

    if let Some(replay) = arg_val(&args, "--replay") {
        let f = File::open(&replay).expect("open replay file");
        let mut s = String::new();
        std::io::BufReader::new(f)
            .read_to_string(&mut s)
            .expect("read replay");
        for line in s.lines() {
            if let Ok(ev) = serde_json::from_str::<Value>(line.trim()) {
                let at = event_at(&ev).unwrap_or(now_secs());
                state.handle(&ev, at + 0.1);
            }
        }
        let list: Vec<Value> = state
            .battles
            .iter()
            .map(|b| slim_battle(b, &tables))
            .collect();
        println!(
            "{}",
            serde_json::to_string(&json!({"version": state.version, "battles": list})).unwrap()
        );
        return;
    }

    let Some(server) = server else { return };
    let port = server
        .server_addr()
        .to_ip()
        .expect("loopback address")
        .port();
    // Import from another board only when explicitly requested in development.
    let python_board = arg_val(&args, "--python-board").unwrap_or_default();
    let log_path = runtime.join("rust-shadow.log");
    let settings_path = settings_file(&root);
    let watch_path = runtime.join("watch.json");
    let initial_watch = std::fs::read_to_string(&watch_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| WatchConfig::from_value(v).ok())
        .unwrap_or_default()
        .cleaned();
    let runtime_settings = RuntimeSettings::load(&settings_path).cleaned();
    let initial_overlay = runtime_settings.overlay_enabled;
    let initial_hide = runtime_settings.overlay_auto_hide_secs;
    state.capture_outside_enabled = runtime_settings.capture_outside_enabled;
    state.keep = (runtime_settings.history_max_records as usize).saturating_add(32);
    let initial_presenter = presenter::OverlayPresenter::for_state(&state);
    let app = Arc::new(Mutex::new(App {
        core: state,
        started_at: now0,
        overlay_enabled: initial_overlay,
        overlay_auto_hide_secs: initial_hide,
        settings: runtime_settings,
        presenter: initial_presenter,
        watch: initial_watch,
        store,
        ..App::default()
    }));
    {
        let a = app.lock().unwrap_or_else(|e| e.into_inner());
        let n = a.core.battles.len();
        println!(
            "rust shadow starting port={} toolbox={} battles_loaded={}",
            port, toolbox, n
        );
        shadow_log(
            &log_path,
            &format!(
                "rust shadow starting port={} toolbox={} python_board={} battles_loaded={}",
                port, toolbox, python_board, n
            ),
        );
    }
    let tables_retention = Arc::clone(&tables);
    let db_path_retention = db_path.clone();
    if !args.iter().any(|arg| arg == "--offline") {
        let client = Client::new(&toolbox);
        let sh = app.clone();
        let py = python_board;
        let lp = log_path.clone();
        thread::spawn(move || sse_loop(sh, client, py, lp));
    }
    {
        let sh = app.clone();
        let lp = log_path.clone();
        thread::spawn(move || {
            let mut last = u64::MAX;
            loop {
                thread::sleep(Duration::from_secs(2));
                let mut a = sh.lock().unwrap_or_else(|e| e.into_inner());
                let mut pruned = 0usize;
                let App {
                    core,
                    store,
                    watch,
                    settings,
                    ..
                } = &mut *a;
                if let Some(st) = store.as_ref() {
                    match retention::enforce(
                        core,
                        &tables_retention,
                        watch,
                        settings,
                        st,
                        &db_path_retention,
                        now_secs(),
                    ) {
                        Ok(n) => pruned = n,
                        Err(e) => shadow_log(&lp, &format!("retention failed: {}", e)),
                    }
                }
                if pruned > 0 {
                    a.history_generation += 1;
                }
                let ver = a.core.version;
                if ver != last || pruned > 0 {
                    if let Some(st) = &a.store {
                        if let Err(e) = st.save_state(&a.core, now_secs()) {
                            shadow_log(&lp, &format!("snapshot save failed: {}", e));
                        }
                    }
                    if pruned > 0 {
                        shadow_log(&lp, &format!("retention removed {} records/events", pruned));
                    }
                    last = ver;
                }
            }
        });
    }
    let control_token = make_control_token();
    let mut poll_cache = poll::PollCache::default();
    for mut request in server.incoming_requests() {
        let method = request.method().as_str().to_string();
        let url = request.url().to_string();
        let path = url.split('?').next().unwrap_or("/").to_string();
        let query = url
            .split_once('?')
            .map(|(_, q)| q.to_string())
            .unwrap_or_default();
        if !request.headers().iter().any(|h| {
            h.field.equiv("Host")
                && h.value.as_str().split(':').next().is_some_and(|host| {
                    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost")
                })
        }) {
            json_response(
                request,
                json!({"ok": false, "error": "local host required"}),
                403,
            );
            continue;
        }
        if method == "POST" {
            let authorized = request
                .headers()
                .iter()
                .any(|h| h.field.equiv("X-Board-Token") && h.value.as_str() == control_token);
            let is_ctl = path == "/api/settings"
                || path == "/api/clear"
                || path == "/api/quit"
                || path == "/api/watch";
            if !is_ctl {
                json_response(request, json!({"ok": false, "error": "not found"}), 404);
                continue;
            }
            if !authorized {
                json_response(
                    request,
                    json!({"ok": false, "error": "forbidden: invalid X-Board-Token"}),
                    403,
                );
                continue;
            }
            if path == "/api/quit" {
                // A launcher owns its children. Never enumerate or terminate other processes.
                let mut a = app.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(store) = a.store.take() {
                    if let Err(e) = store.save_state(&a.core, now_secs()) {
                        a.store = Some(store);
                        shadow_log(&log_path, &format!("shutdown snapshot failed: {e}"));
                        json_response(request, json!({"ok": false, "error": e}), 500);
                        continue;
                    }
                }
                json_response(
                    request,
                    json!({"ok": true, "msg": "看板服务已保存并退出"}),
                    200,
                );
                return;
            }
            if path == "/api/watch" {
                let mut body = String::new();
                let _ = request.as_reader().read_to_string(&mut body);
                let parsed = serde_json::from_str::<Value>(&body)
                    .map_err(|e| e.to_string())
                    .and_then(WatchConfig::from_value);
                match parsed {
                    Ok(config) => {
                        let config = config.cleaned();
                        if let Err(e) = std::fs::write(
                            &watch_path,
                            serde_json::to_string_pretty(&config).unwrap_or_default(),
                        ) {
                            json_response(request, json!({"ok":false,"error":e.to_string()}), 500);
                            continue;
                        }
                        let (version, watch) = {
                            let mut a = app.lock().unwrap_or_else(|e| e.into_inner());
                            a.watch = config;
                            a.history_generation += 1;
                            let App {
                                presenter, watch, ..
                            } = &mut *a;
                            presenter.refresh_watch(watch);
                            a.core.version += 1;
                            (a.core.version, a.watch.clone())
                        };
                        let groups_summary: Vec<String> = watch
                            .groups
                            .iter()
                            .enumerate()
                            .map(|(i, g)| {
                                format!(
                                    "{}[{}] bonuses={:?} natures={:?} nature_up={:?} nature_down={:?} medals={:?}",
                                    i + 1,
                                    g.species,
                                    g.bonuses,
                                    g.natures,
                                    g.nature_up,
                                    g.nature_down,
                                    g.medals
                                )
                            })
                            .collect();
                        shadow_log(
                            &log_path,
                            &format!(
                                "api/watch enabled={} groups={} {}",
                                watch.enabled,
                                watch.groups.len(),
                                groups_summary.join(" | ")
                            ),
                        );
                        json_response(
                            request,
                            json!({"ok": true, "watch": watch, "version": version}),
                            200,
                        );
                    }
                    Err(e) => json_response(
                        request,
                        json!({"ok": false, "error": format!("invalid watch config: {}", e)}),
                        400,
                    ),
                }
                continue;
            }
            if path == "/api/clear" {
                let result: Result<usize, String> = (|| {
                    let mut a = app.lock().unwrap_or_else(|e| e.into_inner());
                    let n = a.core.battles.len() + a.core.wild_captures.len();
                    if let Some(st) = &a.store {
                        st.clear_events()?;
                        let empty = battle_core::State::default();
                        st.save_state(&empty, now_secs())?;
                        st.compact()?;
                    }
                    let old = &mut a.core;
                    // Clear previous battle intervals too, otherwise a catch immediately
                    // after clearing can be attributed to a battle that no longer exists.
                    *old = State {
                        keep: old.keep,
                        version: old.version + 1,
                        pet_names: std::mem::take(&mut old.pet_names),
                        natures: std::mem::take(&mut old.natures),
                        capture_outside_enabled: old.capture_outside_enabled,
                        popup_seq: old.popup_seq,
                        wild_seq: old.wild_seq,
                        wild_update_seq: old.wild_update_seq,
                        capture_event_seq: old.capture_event_seq,
                        ..State::default()
                    };
                    a.presenter = presenter::OverlayPresenter::for_state(&a.core);
                    a.history_generation += 1;
                    poll_cache = poll::PollCache::default();
                    Ok(n)
                })();
                match result {
                    Ok(n) => {
                        shadow_log(&log_path, &format!("api/clear: cleared {}", n));
                        json_response(request, json!({"ok": true, "cleared": n}), 200);
                    }
                    Err(e) => {
                        shadow_log(&log_path, &format!("api/clear failed: {}", e));
                        json_response(request, json!({"ok": false, "error": e}), 500);
                    }
                }
                continue;
            }
            let mut update = serde_json::Map::new();
            for part in query.split('&') {
                if let Some(v) = part.strip_prefix("overlay=") {
                    let v = v.to_ascii_lowercase();
                    update.insert(
                        "overlay_enabled".into(),
                        json!(!(v == "0" || v == "false" || v == "off")),
                    );
                }
            }
            let mut body = String::new();
            let _ = request.as_reader().read_to_string(&mut body);
            if let Ok(Value::Object(o)) = serde_json::from_str::<Value>(&body) {
                for (k, v) in o {
                    update.insert(k, v);
                }
            }
            let before = app
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings
                .clone();
            let mut snapshot = before.clone();
            snapshot.apply_json(&Value::Object(update));
            if before != snapshot {
                if let Err(e) = snapshot.save(&settings_path) {
                    json_response(request, json!({"ok":false,"error": e}), 500);
                    continue;
                }
                let mut a = app.lock().unwrap_or_else(|e| e.into_inner());
                a.settings = snapshot.clone();
                a.overlay_enabled = snapshot.overlay_enabled;
                a.overlay_auto_hide_secs = snapshot.overlay_auto_hide_secs;
                a.core.keep = (snapshot.history_max_records as usize).saturating_add(32);
                a.core.capture_outside_enabled = snapshot.capture_outside_enabled;
                a.core.version += 1;
                drop(a);
                shadow_log(
                    &log_path,
                    &format!(
                        "api/settings {}",
                        serde_json::to_string(&snapshot).unwrap_or_default()
                    ),
                );
            }
            json_response(
                request,
                json!({"ok": true, "settings": snapshot, "overlay_enabled": snapshot.overlay_enabled}),
                200,
            );
            continue;
        }
        if method != "GET" {
            json_response(
                request,
                json!({"ok": false, "error": "method not allowed"}),
                405,
            );
            continue;
        }
        if path == "/api/clear" || path == "/api/quit" {
            json_response(
                request,
                json!({"ok": false, "error": "method not allowed: use POST with X-Board-Token"}),
                405,
            );
            continue;
        }
        if path == "/api/token" {
            let native = request
                .remote_addr()
                .is_some_and(|addr| addr.ip().is_loopback())
                && request
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("X-Board-Client") && h.value.as_str() == "native")
                && !request.headers().iter().any(|h| h.field.equiv("Origin"));
            if native {
                json_response(request, json!({"token": control_token}), 200);
            } else {
                json_response(
                    request,
                    json!({"ok": false, "error":"native client required"}),
                    403,
                );
            }
        } else if path == "/api/state" {
            let a = app.lock().unwrap_or_else(|e| e.into_inner());
            let now = now_secs();
            let ok = upstream_ok(&a, now);
            let idle = if a.last_recv > 0.0 {
                Some(((now - a.last_recv) * 10.0).round() / 10.0)
            } else {
                None
            };
            let mut note = String::new();
            if !a.connected {
                note = "工具箱事件流未连接（请打开工具箱窗口并点「开始连接」）".to_string();
                if let Some(e) = &a.last_error {
                    note = format!("{}：{}", note, e);
                }
            } else if idle.unwrap_or(0.0) > 30.0 {
                note = format!(
                    "工具箱事件流已连接但 {:.0} 秒无数据（可能半挂，请检查工具箱/登录）",
                    idle.unwrap_or(0.0)
                );
            }
            let battles = a.core.battles.clone();
            let err_age = if a.last_error_at > 0.0 {
                Some(((now - a.last_error_at) * 10.0).round() / 10.0)
            } else {
                None
            };
            let mut body = json!({"version": a.core.version, "source": "rust-v3-shadow", "alive": ok, "upstream_ok": ok, "note": note,
                "db": db_path, "log": log_path.to_string_lossy(),
                "uptime_secs": (now - a.started_at).round(),
                "logstat": {"alive": ok, "thread_alive": true, "connected": a.connected, "upstream_ok": ok, "last_event_age": idle,
                    "last_error": a.last_error.as_deref(), "last_error_age": err_age, "connect_attempts": a.connect_attempts},
                "connected": a.connected, "events_seen": a.events_seen});
            drop(a);
            body["battles"] = Value::Array(
                battles
                    .into_iter()
                    .map(|b| enrich_detail(b, &tables))
                    .collect(),
            );
            json_response(request, body, 200);
        } else if path == "/api/overlay-state" {
            json_bytes(request, poll_cache.overlay(&app, &tables, now_secs()), 200);
        } else if path == "/api/wild" {
            json_bytes(request, poll_cache.history(&app, &tables, true), 200);
        } else if path == "/api/meta" {
            json_bytes(request, poll_cache.meta(&app, now_secs()), 200);
        } else if path == "/api/latest" {
            let a = app.lock().unwrap_or_else(|e| e.into_inner());
            let mut bs: Vec<Value> = Vec::new();
            if let Some(b) = a.core.battles.first() {
                let mut slim = slim_battle(b, &tables);
                slim["watch_eval"] = evaluate_watch(&a.watch, &slim);
                bs.push(slim);
            }
            let mut body = json!({"version": a.core.version, "overlay_enabled": a.overlay_enabled, "overlay_auto_hide_secs": a.overlay_auto_hide_secs, "overlay_minimal_mode": a.settings.overlay_minimal_mode, "watch": a.watch});
            drop(a);
            body["battles"] = Value::Array(bs);
            json_response(request, body, 200);
        } else if path == "/api/list" {
            json_bytes(request, poll_cache.history(&app, &tables, false), 200);
        } else if let Some(id) = path.strip_prefix("/api/battle/") {
            let a = app.lock().unwrap_or_else(|e| e.into_inner());
            let record = a
                .core
                .battles
                .iter()
                .chain(a.core.wild_captures.iter())
                .find(|b| b.get("id").and_then(Value::as_str) == Some(id))
                .cloned();
            drop(a);
            if let Some(b) = record {
                let mut detail = enrich_detail(b, &tables);
                let slim = slim_battle(&detail, &tables);
                merge_detail_derived(&mut detail, &slim, &tables);
                json_response(request, detail, 200);
            } else {
                json_response(request, json!({"error": "not found"}), 404);
            }
        } else if path == "/api/health" {
            let a = app.lock().unwrap_or_else(|e| e.into_inner());
            let now = now_secs();
            let idle = if a.last_recv > 0.0 {
                Some(((now - a.last_recv) * 10.0).round() / 10.0)
            } else {
                None
            };
            let err_age = if a.last_error_at > 0.0 {
                Some(((now - a.last_error_at) * 10.0).round() / 10.0)
            } else {
                None
            };
            let body = json!({"ok": true, "pid": std::process::id(), "poll_cache": poll_cache.stats(), "persistence": a.store.is_some(),
                    "upstream_ok": upstream_ok(&a, now), "connected": a.connected, "events_seen": a.events_seen,
                    "core_events": a.core_events, "battles": a.core.battles.len(), "version": a.core.version,
                    "last_error": a.last_error.as_deref(), "last_error_age": err_age, "last_event_age": idle,
                    "uptime_secs": (now - a.started_at).round(), "connect_attempts": a.connect_attempts});
            drop(a);
            json_response(request, body, 200);
        } else if path == "/api/watch" {
            let watch = app.lock().unwrap_or_else(|e| e.into_inner()).watch.clone();
            json_response(request, json!({"ok": true, "watch": watch}), 200);
        } else if path == "/api/settings" {
            let settings = app
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings
                .clone();
            json_response(
                request,
                json!({"ok": true, "overlay_enabled": settings.overlay_enabled, "overlay_auto_hide_secs": settings.overlay_auto_hide_secs, "settings": settings, "source": "rust-v3-shadow"}),
                200,
            );
        } else if path == "/" {
            let index = root.join("3-战斗看板").join("index.html");
            match std::fs::read(&index) {
                Ok(bytes) => {
                    let mut html = String::from_utf8_lossy(&bytes).into_owned();
                    let token_json =
                        serde_json::to_string(&control_token).unwrap_or_else(|_| "\"\"".into());
                    let inject = format!("<script>window.__BOARD_TOKEN__={};</script>", token_json);
                    if let Some(pos) = html.find("</head>") {
                        html.insert_str(pos, &inject);
                    } else {
                        html = format!("{}{}", inject, html);
                    }
                    binary_response(
                        request,
                        html.into_bytes(),
                        "text/html; charset=utf-8",
                        200,
                        false,
                    );
                }
                Err(_) => json_response(
                    request,
                    json!({"ok": false, "error": "index.html missing"}),
                    404,
                ),
            }
        } else if let Some(rel) = path.strip_prefix("/icons/") {
            match icon_file(&root, rel) {
                Some(p) => match std::fs::read(&p) {
                    Ok(body) => {
                        let ct = content_type_for(&p);
                        binary_response(request, body, ct, 200, true);
                    }
                    Err(_) => json_response(
                        request,
                        json!({"ok": false, "error": "icon unreadable"}),
                        404,
                    ),
                },
                None => json_response(
                    request,
                    json!({"ok": false, "error": "icon not found"}),
                    404,
                ),
            }
        } else if let Some(sid) = path.strip_prefix("/petart/") {
            let sid = sid.trim_matches('/');
            match art_file(&root, &tables.portraits.images, sid) {
                Some(p) => match std::fs::read(&p) {
                    Ok(body) => binary_response(request, body, "image/webp", 200, true),
                    Err(_) => json_response(
                        request,
                        json!({"ok": false, "msg": "无法读取本地立绘"}),
                        404,
                    ),
                },
                None => json_response(
                    request,
                    json!({"ok": false, "msg": "没有这个 id 的立绘"}),
                    404,
                ),
            }
        } else {
            json_response(
                request,
                json!({"ok": false, "error": "not found", "service": "rust-v3-shadow", "port": port}),
                404,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub(super) struct TestRoot(pub(super) PathBuf);
    impl TestRoot {
        pub(super) fn create() -> Self {
            let path = std::env::temp_dir().join(format!("roco-test-{}", make_control_token()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        pub(super) fn write(&self, name: &str, data: &str) {
            let file = self.0.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, data).unwrap();
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn resources_are_optional_and_have_priority_over_legacy_paths() {
        let root = TestRoot::create();
        let r = &root.0;
        assert!(load_tables(&config_dir(r)).pet_names.is_empty());
        assert_eq!(settings_file(r), r.join(".runtime/settings.json"));
        root.write("3-战斗看板/settings.json", "{}");
        assert_eq!(settings_file(r), r.join("3-战斗看板/settings.json"));
        root.write(".runtime/settings.json", "{}");
        assert_eq!(settings_file(r), r.join(".runtime/settings.json"));
        root.write(
            "4-协议分析/提取记录/config/tables/petbase.json",
            r#"{"1":{"n":"旧表"}}"#,
        );
        assert_eq!(load_tables(&config_dir(r)).pet_names["1"], "旧表");
        root.write("resources/tables/petbase.json", r#"{"1":{"n":"新表"}}"#);
        assert_eq!(load_tables(&config_dir(r)).pet_names["1"], "新表");
        let images = json!({"1":{"p":"one"}});
        root.write("3-战斗看板/icons/Pet256/JL_one.webp", "first");
        assert_eq!(
            fs::read_to_string(art_file(r, &images, "1").unwrap()).unwrap(),
            "first"
        );
        root.write("resources/icons/Pet256/JL_one.webp", "second");
        assert_eq!(
            fs::read_to_string(art_file(r, &images, "1").unwrap()).unwrap(),
            "second"
        );
        root.write("resources/petart/JL_one.webp", "third");
        assert_eq!(
            fs::read_to_string(art_file(r, &images, "1").unwrap()).unwrap(),
            "third"
        );
        root.write("resources/petart/1.webp", "fourth");
        assert_eq!(
            fs::read_to_string(art_file(r, &Value::Null, "1").unwrap()).unwrap(),
            "fourth"
        );
        assert!(art_file(r, &images, "../1").is_none());
    }

    #[test]
    fn static_path_traversal_is_rejected() {
        let root = TestRoot::create();
        root.write("resources/icons/blood/img_cao_png.webp", "test");
        root.write("resources/index.html", "outside");
        root.write("data/rocom.db", "outside");
        let base = root.0.join("resources/icons");
        assert!(safe_rel_file(&base, "../index.html").is_none());
        assert!(safe_rel_file(&base, "../../data/rocom.db").is_none());
        assert!(safe_rel_file(&base, "blood/../../index.html").is_none());
        assert!(safe_rel_file(&base, "blood/img_cao_png.webp").is_some());
    }

    #[test]
    fn static_content_types_are_known() {
        assert_eq!(content_type_for(Path::new("x.webp")), "image/webp");
        assert_eq!(content_type_for(Path::new("x.png")), "image/png");
        assert_eq!(
            content_type_for(Path::new("x.html")),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            content_type_for(Path::new("x.bin")),
            "application/octet-stream"
        );
    }

    #[test]
    fn pve_placeholder_is_hidden_but_actual_nature_and_dice_are_preserved() {
        let mut tables = Tables::default();
        tables.natures.insert(30, "踏实".into());
        tables.natures.insert(17, "温顺".into());
        tables.effects.insert(30, ("生命".into(), "速度".into()));
        let mut b =
            json!({"battle_kind":"pve","units":[{"raw":{"nature":30,"nature_name":"踏实"}}]});
        let raw = |row: &Value| enrich_detail(row.clone(), &tables)["units"][0]["raw"].clone();
        assert!(raw(&b)["nature_name"].is_null());
        assert!(slim_battle(&b, &tables)["nature_up"].is_null());
        b["units"][0]["raw"]["nature"] = json!(17);
        assert_eq!(raw(&b)["nature_name"], "温顺");
        assert_eq!(slim_battle(&b, &tables)["nature"], "温顺");
        b["units"][0]["raw"]["nature"] = json!(30);
        b["caught"] = json!({"pet":{"nature":30}});
        assert_eq!(raw(&b)["nature_name"], "踏实");
        b["caught"] = Value::Null;
        b["battle_kind"] = json!("dice");
        assert_eq!(raw(&b)["nature_name"], "踏实");
        assert_eq!(slim_battle(&b, &tables)["nature_up"], "生命");
    }

    #[test]
    fn event_percentiles_and_nature_survive_without_optional_tables() {
        let tables = Tables::default();
        let mut b = json!({"battle_kind":"dice","units":[{"raw":{
            "nature":19,"nature_name":"慎重","height_pct":83.02,"weight_pct":81.08,"elements":[3,4]
        }}]});
        let slim = slim_battle(&b, &tables);
        assert_eq!(slim["nature"], "慎重");
        assert_eq!(slim["height_pct"], 83.02);
        assert_eq!(slim["weight_pct"], 81.08);
        let mut detail = enrich_detail(b.clone(), &tables);
        merge_detail_derived(&mut detail, &slim, &tables);
        let raw = &detail["units"][0]["raw"];
        assert_eq!(raw["nature_name"], "慎重");
        assert_eq!(raw["height_pct"], 83.02);
        assert_eq!(raw["elements"], json!([3, 4]));
        b["units"][0]["raw"]["weight_pct"] = json!(111);
        assert!(slim_battle(&b, &tables)["weight_pct"].is_null());
    }

    #[test]
    fn medal_ids_keep_name_and_icon_slots_across_missing_or_shared_assets() {
        let b = json!({"units":[{"raw":{"voice":100}}],"caught":{
            "medal_items":[
                {"id":1,"name":"伙伴","icon":""},
                {"id":2,"name":"伙伴","icon":"b.webp"},
                {"id":3,"icon":"b.webp"},
                {"id":4,"name":"星光"}
            ],
            "pet":{"medal_items":{"id":4,"icon":"c.webp"},"medal_ids":[1,2,3,4,5],"wear_medal":0}
        }});
        let tables = Tables::default();
        let slim = slim_battle(&b, &tables);
        assert_eq!(
            slim["medal_names"],
            json!(["伙伴", "伙伴", "奖牌 3", "星光", "奖牌 5", "婉转声"])
        );
        assert_eq!(
            slim["medals"],
            json!([
                "",
                "icons/medal/b.webp",
                "icons/medal/b.webp",
                "icons/medal/c.webp",
                "",
                ""
            ])
        );
        for idx in 0..5 {
            assert_eq!(slim["medal_items"][idx]["id"], idx + 1);
        }
        let mut detail = b;
        merge_detail_derived(&mut detail, &slim, &tables);
        let raw = &detail["units"][0]["raw"];
        assert_eq!(raw["medal_items"], slim["medal_items"]);
        assert_eq!(raw["medal_icons"], slim["medals"]);
    }

    #[test]
    fn captured_special_medals_resolve_from_ids_and_wear_medal() {
        let root = TestRoot::create();
        let mut names = json!({});
        let mut icons = json!({});
        for (id, name) in [
            (1010, "完美无瑕"),
            (1027, "晨光破晓"),
            (1005, "轻风之息"),
            (1006, "王国颂歌"),
            (1001, "大块头"),
        ] {
            names[id.to_string()] = json!({"name":name});
            icons[id.to_string()] = json!(format!("test_{id}"));
            root.write(&format!("resources/icons/medal/test_{id}.webp"), "test");
        }
        root.write("resources/tables/medal.json", &names.to_string());
        root.write("resources/tables/medal_icons.json", &icons.to_string());
        let tables = load_tables(&config_dir(&root.0));
        let caught = json!({"pet": {"wear_medal": 1006, "medal_ids": [1010, 1027, 1005, 1001]}});
        let items = captured_medal_items(Some(&caught), &tables);
        let names: Vec<&str> = items
            .iter()
            .filter_map(|m| m.get("name").and_then(Value::as_str))
            .collect();
        for want in ["完美无瑕", "晨光破晓", "轻风之息", "王国颂歌", "大块头"] {
            assert!(names.contains(&want), "missing {} in {:?}", want, names);
        }
        for item in &items {
            let icon = item.get("icon").and_then(Value::as_str).unwrap_or("");
            assert!(icon.starts_with("icons/medal/"), "bad icon {}", icon);
            let rel = icon.strip_prefix("icons/").unwrap_or(icon);
            assert!(
                icon_file(&root.0, rel).is_some(),
                "missing icon file {}",
                icon
            );
        }
        // Explicit legacy item and wear_medal duplicate are de-duplicated.
        let explicit = json!({"medal_items": [{"id": 1010, "name": "完美无瑕", "icon": "icons/medal/img_MedalIcon_Perfect.webp"}], "pet": {"wear_medal": 1010}});
        let only_one = captured_medal_items(Some(&explicit), &tables);
        assert_eq!(only_one.len(), 1);
        assert_eq!(only_one[0]["name"], "完美无瑕");
    }
}

#[cfg(test)]
mod species_name_tests {
    use super::*;

    #[test]
    fn numeric_form_id_is_the_display_name_authority() {
        let mut tables = Tables::default();
        tables.pet_names.insert("3805".into(), "乐乐鲨".into());
        tables.pet_names.insert("5025".into(), "圣光迪莫".into());
        // Stale raw.species_name, a player nickname, and an older wire name must not win over id.
        let row = json!({"units":[{"raw":{"base_conf_id":3805,"species_name":"旧错误名","name":"玩家昵称"}}]});
        assert_eq!(species_of(&row, &tables), "乐乐鲨");
        let row = json!({"units":[{"raw":{"base_conf_id":5025,"name":"旧译名"}}]});
        assert_eq!(species_of(&row, &tables), "圣光迪莫");
        // Unknown/internal ids retain the payload name instead of showing a bare number.
        let row = json!({"units":[{"raw":{"base_conf_id":9006,"name":"龙棋士"}}]});
        assert_eq!(species_of(&row, &tables), "龙棋士");
        let row = json!({"units":[{"raw":{"name":"测试精灵"}}]});
        assert_eq!(species_of(&row, &tables), "测试精灵");
    }
}
