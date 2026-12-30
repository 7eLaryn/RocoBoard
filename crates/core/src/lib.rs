//! Pure battle state machine ported from the Python V3Follower (no I/O, injectable clock).
use chrono::{DateTime, Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

pub const STALE_REPLAY_SEC: f64 = 12.0;
pub const ACTIVE_STALE_SEC: f64 = 1800.0;

fn default_keep() -> usize {
    2000
}

fn v_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().map(|x| x as i64))
        .or_else(|| v.as_f64().map(|x| x as i64))
        .or_else(|| v.as_str().and_then(|s| s.parse::<i64>().ok()))
}
fn v_f64(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_i64().map(|x| x as f64))
        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
}
fn get_f64(v: &Value, k: &str) -> Option<f64> {
    v.get(k).and_then(v_f64)
}
fn get_i64(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(v_i64)
}
fn get_str<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// Toolbox refreshes can contain only the fields that changed. Do not
/// discard the previous ID, species, medals or attributes on a partial update.
fn refreshed_pet(record: &Value, update: &Value) -> Value {
    let mut pet = record["caught"]["pet"].clone();
    if let (Some(dst), Some(src)) = (pet.as_object_mut(), update.as_object()) {
        for (key, value) in src {
            if key == "attributes" {
                if let (Some(attrs), Some(patch)) = (
                    dst.get_mut(key).and_then(Value::as_object_mut),
                    value.as_object(),
                ) {
                    attrs.extend(patch.clone());
                    continue;
                }
            }
            dst.insert(key.clone(), value.clone());
        }
        pet
    } else {
        update.clone()
    }
}

fn pet_stat_list(pet: &Value) -> Vec<Value> {
    let Some(attrs) = pet.get("attributes").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, val) in attrs {
        if !val.is_object() {
            continue;
        }
        let (name, icon) = match key.as_str() {
            "hp" => ("生命", "01"),
            "attack" => ("物攻", "02"),
            "defense" => ("物防", "03"),
            "spAttack" => ("魔攻", "04"),
            "spDefense" => ("魔防", "05"),
            "speed" => ("速度", "06"),
            _ => continue,
        };
        let raw = val.get("talent").and_then(v_f64).unwrap_or(0.0).max(0.0);
        // Some v3 individuals store talent as 0..60; normalize back to the display scale, capped at +10.
        let scaled = if raw > 10.0 { raw / 6.0 } else { raw };
        let talent = ((scaled * 10.0).round() / 10.0).clamp(0.0, 10.0);
        out.push(json!({
            "key": key, "name": name,
            "icon": format!("icons/filter/ui_pet_attribute_{}_png.webp", icon),
            "talent": talent, "bonus": talent > 0.0, "nature": 0,
            "base": val.get("base").cloned().unwrap_or(Value::Null),
        }));
    }
    out
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().map(|x| x != 0).unwrap_or(false),
        Some(Value::String(s)) => {
            matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
        }
        _ => false,
    }
}

/// `dice_enter.event.suspected=true` is the toolbox's pre-shield "疑似异色" hint.
fn apply_dice_prediction(rec: &mut Value, ev: &Value, body: &Value) {
    let suspected = truthy(ev.get("suspected")) || truthy(body.get("suspected"));
    if suspected {
        rec["mutation_pred"] = json!({"shiny": true});
        rec["suspected"] = json!({"shiny": true});
    } else if let Some(o) = rec.as_object_mut() {
        o.remove("mutation_pred");
        o.remove("suspected");
    }
}

fn apply_mutation_flags(sb: &mut Value, mutation: Option<i64>, blood: Option<i64>) {
    let Some(o) = sb.as_object_mut() else {
        return;
    };
    match mutation {
        Some(1 | 9) => {
            o.insert("shiny".into(), json!(true));
        }
        Some(8) => {
            o.insert("colorful".into(), json!(true));
        }
        Some(10) => {
            o.insert("shiny".into(), json!(true));
            o.insert("colorful".into(), json!(true));
        }
        Some(32) => {
            o.insert("mut32".into(), json!(true));
        }
        _ => {}
    }
    match blood {
        Some(24) => {
            o.insert("fantastic".into(), json!(true));
        }
        Some(23) => {
            o.insert("nightmare".into(), json!(true));
        }
        _ => {}
    }
}
fn pet_shield_break(raw: &Value) -> Value {
    let mut sb = json!({
        "base_conf_id": raw.get("base_conf_id"),
        "name": raw.get("name"),
        "height": raw.get("height"),
        "weight": raw.get("weight"),
        "voice": raw.get("voice"),
    });
    apply_mutation_flags(&mut sb, None, raw.get("blood_id").and_then(v_i64));
    sb
}

fn ts_hms(epoch: f64) -> String {
    Local
        .timestamp_millis_opt((epoch * 1000.0) as i64)
        .single()
        .map(|d| d.format("%H:%M:%S").to_string())
        .unwrap_or_default()
}
pub fn event_at(ev: &Value) -> Option<f64> {
    let s = ev.get("at")?.as_str()?;
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp_micros() as f64 / 1_000_000.0)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActiveBattle {
    pub kind: String,
    pub record_id: String,
    pub start: f64,
    #[serde(default)]
    pub pve_id: Option<String>,
    #[serde(default)]
    pub actor: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct State {
    #[serde(default = "default_keep")]
    pub keep: usize,
    #[serde(default)]
    pub version: u64,
    #[serde(default)]
    pub battles: Vec<Value>,
    #[serde(default)]
    pub active: Option<ActiveBattle>,
    #[serde(default)]
    pub longqi_active: bool,
    #[serde(default)]
    pub longqi_start: Option<f64>,
    #[serde(default)]
    pub longqi_intervals: Vec<(f64, f64)>,
    #[serde(default)]
    pub battle_intervals: Vec<(f64, f64, String)>,
    #[serde(default)]
    pub popup_seq: i64,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub last_event: f64,
    #[serde(default)]
    pub wild_captures: Vec<Value>,
    #[serde(default)]
    pub wild_seq: u64,
    #[serde(default)]
    pub wild_update_seq: u64,
    #[serde(default)]
    pub capture_event_seq: u64,
    #[serde(skip)]
    pub capture_outside_enabled: bool,
    #[serde(skip)]
    pub pet_names: HashMap<String, String>,
    #[serde(skip)]
    pub natures: HashMap<i64, String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            keep: 2000,
            version: 0,
            battles: vec![],
            active: None,
            longqi_active: false,
            longqi_start: None,
            longqi_intervals: vec![],
            battle_intervals: vec![],
            popup_seq: 0,
            seq: 0,
            last_event: 0.0,
            wild_captures: vec![],
            wild_seq: 0,
            wild_update_seq: 0,
            capture_event_seq: 0,
            capture_outside_enabled: false,
            pet_names: HashMap::new(),
            natures: HashMap::new(),
        }
    }
}

/// Override display names from the toolbox Pokédex (`api_handbook.json`).
///
/// The snapshot is the most authoritative public species/form list available to
/// the board. `petbase.json` remains the offline fallback for ids it lacks.
/// Looks first in the native resource tables directory, then in the newest
/// extracted `v*_api` snapshot beside the legacy config tables.
pub fn apply_handbook_names(cfg_dir: &Path, names: &mut HashMap<String, String>) -> usize {
    let mut candidates = vec![cfg_dir.join("api_handbook.json")];
    if let Some(extract) = cfg_dir.ancestors().nth(2) {
        let mut snapshots: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir(extract)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let file = entry.file_name().to_string_lossy().to_string();
                let version = file
                    .strip_prefix('v')?
                    .strip_suffix("_api")?
                    .parse::<u32>()
                    .ok()?;
                let path = entry.path().join("api_handbook.json");
                path.is_file().then_some((version, path))
            })
            .collect();
        snapshots.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
        candidates.extend(snapshots.into_iter().map(|(_, path)| path));
    }
    for path in candidates {
        let Ok(txt) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(&txt) else {
            continue;
        };
        let Some(entries) = value.get("handbook").and_then(Value::as_array) else {
            continue;
        };
        let mut applied = 0usize;
        for entry in entries {
            let entry_name = entry
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if let Some(forms) = entry.get("forms").and_then(Value::as_array) {
                for form in forms {
                    let id = form
                        .get("petbaseId")
                        .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()));
                    let name = form
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    if let (Some(id), false) = (id, name.is_empty()) {
                        names.insert(id.to_string(), name.to_string());
                        applied += 1;
                    }
                }
            } else if let Some(ids) = entry.get("petbaseIds").and_then(Value::as_array) {
                for id in ids.iter().filter_map(Value::as_i64) {
                    if !entry_name.is_empty() {
                        names.insert(id.to_string(), entry_name.to_string());
                        applied += 1;
                    }
                }
            }
        }
        if applied > 0 {
            return applied;
        }
    }
    0
}

impl State {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn load_tables(&mut self, cfg_dir: &Path) -> Result<(), String> {
        let pb =
            std::fs::read_to_string(cfg_dir.join("petbase.json")).map_err(|e| e.to_string())?;
        let pv: Value = serde_json::from_str(&pb).map_err(|e| e.to_string())?;
        if let Some(o) = pv.as_object() {
            for (k, v) in o {
                if let Some(n) = v.get("n").and_then(Value::as_str) {
                    self.pet_names.insert(k.clone(), n.to_string());
                }
            }
        }
        apply_handbook_names(cfg_dir, &mut self.pet_names);
        let nv = std::fs::read_to_string(cfg_dir.join("nature.json")).map_err(|e| e.to_string())?;
        let nv: Value = serde_json::from_str(&nv).map_err(|e| e.to_string())?;
        if let Some(o) = nv.as_object() {
            for (k, v) in o {
                if let (Ok(id), Some(name)) = (k.parse::<i64>(), v.as_str()) {
                    self.natures.insert(id, name.to_string());
                }
            }
        }
        Ok(())
    }

    pub fn normalize_loaded(&mut self, now: f64) {
        for b in &mut self.battles {
            let kind = get_str(b, "event_kind").unwrap_or("").to_string();
            if b.get("settled").and_then(Value::as_bool) == Some(true)
                && (kind == "pve_battle:end" || kind == "dice_settle")
            {
                b["in_battle"] = json!(false);
            }
            let is_active_kind =
                kind.starts_with("pve_battle:") || kind == "dice_enter" || kind == "dice_reveal";
            if b.get("in_battle").and_then(Value::as_bool) == Some(true)
                && b.get("settled").and_then(Value::as_bool) != Some(true)
                && is_active_kind
            {
                let started = get_f64(b, "started_at").unwrap_or(0.0);
                if started <= 0.0 || now - started > ACTIVE_STALE_SEC {
                    b["settled"] = json!(true);
                    b["in_battle"] = json!(false);
                    if b.get("ended_at").map(|x| x.is_null()).unwrap_or(true) {
                        b["ended_at"] = json!(if started > 0.0 { started } else { now });
                    }
                }
            }
            if b["caught"].is_object()
                && b["captured_at"].is_null()
                && b["popup_trigger"] == "capture"
                && b["popup_at"].is_number()
            {
                b["captured_at"] = b["popup_at"].clone();
            }
            // old python pve placeholder nature -> unknown
            if !b["caught"].is_object()
                && b["battle_kind"] != "dice"
                && get_str(b, "id").unwrap_or("").starts_with("v3-pve-")
            {
                if let Some(unit) = b
                    .get_mut("units")
                    .and_then(Value::as_array_mut)
                    .and_then(|a| a.first_mut())
                {
                    if let Some(raw) = unit.get_mut("raw").and_then(Value::as_object_mut) {
                        let nat = raw.get("nature").cloned().unwrap_or(Value::Null);
                        let placeholder = nat.is_null()
                            || nat.as_i64() == Some(30)
                            || nat.as_str() == Some("30")
                            || nat.as_str() == Some("踏实");
                        if placeholder {
                            raw.insert("nature".into(), Value::Null);
                            for k in ["nature_name", "nature_up", "nature_down", "nature_effect"] {
                                raw.remove(k);
                            }
                        }
                    }
                }
            }
        }
        if let Some(ab) = &self.active {
            if now - ab.start > ACTIVE_STALE_SEC {
                self.active = None;
            }
        }
    }

    fn find_idx(&self, id: &str) -> Option<usize> {
        self.battles
            .iter()
            .position(|b| get_str(b, "id") == Some(id))
    }
    fn find_pve_idx(&self, bid: Option<&str>, rid: &str) -> Option<usize> {
        self.battles.iter().position(|b| {
            get_str(b, "id") == Some(rid) || (bid.is_some() && get_str(b, "pve_id") == bid)
        })
    }
    fn by_id(&self, id: &str) -> Option<Value> {
        self.find_idx(id).map(|i| self.battles[i].clone())
    }

    fn new_popup(&mut self, trigger: &str, now: f64) -> (i64, &'static str, f64) {
        let seq = ((now * 1000.0) as i64).max(self.popup_seq + 1);
        self.popup_seq = seq;
        (
            seq,
            if trigger == "capture" {
                "capture"
            } else {
                "enter"
            },
            now,
        )
    }
    fn attach_popup(rec: &mut Value, seq: i64, trigger: &str, at: f64) {
        rec["popup_seq"] = json!(seq);
        rec["popup_trigger"] = json!(trigger);
        rec["popup_at"] = json!(at);
    }
    fn begin_battle(
        &mut self,
        kind: &str,
        rid: &str,
        start: f64,
        pve_id: Option<String>,
        actor: Option<Value>,
    ) {
        if let Some(ab) = self.active.clone() {
            if ab.record_id != rid {
                self.close_active(None, start);
            }
        }
        self.active = Some(ActiveBattle {
            kind: kind.into(),
            record_id: rid.into(),
            start,
            pve_id,
            actor,
        });
    }
    fn close_active(&mut self, rid: Option<&str>, end: f64) {
        let Some(ab) = self.active.clone() else {
            return;
        };
        if let Some(r) = rid {
            if ab.record_id != r {
                return;
            }
        }
        let t_end = end.max(ab.start);
        self.battle_intervals.push((ab.start, t_end, ab.kind));
        let n = self.battle_intervals.len();
        if n > 500 {
            self.battle_intervals.drain(..n - 500);
        }
        self.active = None;
    }
    fn upsert(&mut self, mut rec: Value) {
        let id = get_str(&rec, "id").unwrap_or("").to_string();
        if let Some(i) = self.find_idx(&id) {
            let old = &self.battles[i];
            for k in ["popup_seq", "popup_trigger", "popup_at"] {
                if rec.get(k).map(|v| v.is_null()).unwrap_or(true) {
                    if let Some(v) = old.get(k) {
                        rec[k] = v.clone();
                    }
                }
            }
            rec["rev"] = json!(old.get("rev").and_then(v_i64).unwrap_or(0) + 1);
            // Late updates to old gids must not replace the foreground card.
            self.battles[i] = rec;
            self.version += 1;
            return;
        }
        self.battles.insert(0, rec);
        if self.battles.len() > self.keep {
            self.battles.truncate(self.keep);
        }
        self.version += 1;
    }

    fn guess_names(&self, ids: &Value) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        if let Some(a) = ids.as_array() {
            for x in a {
                let nm = if let Some(s) = x.as_str() {
                    if let Some(n) = self.pet_names.get(s) {
                        n.clone()
                    } else {
                        s.to_string()
                    }
                } else if let Some(o) = x.as_object() {
                    if let Some(s) = o
                        .get("name")
                        .or_else(|| o.get("petName"))
                        .and_then(Value::as_str)
                    {
                        s.to_string()
                    } else {
                        let idv = o.get("id").or_else(|| o.get("form"));
                        if let Some(id) = idv.and_then(v_i64) {
                            self.pet_names
                                .get(&id.to_string())
                                .cloned()
                                .unwrap_or_else(|| id.to_string())
                        } else if let Some(f) = idv {
                            f.to_string()
                        } else {
                            continue;
                        }
                    }
                } else if let Some(n) = v_i64(x) {
                    self.pet_names
                        .get(&n.to_string())
                        .cloned()
                        .unwrap_or_else(|| n.to_string())
                } else {
                    continue;
                };
                if !nm.is_empty() && !out.contains(&nm) {
                    out.push(nm);
                }
            }
        }
        out
    }

    fn nature_id_by_name(&self, name: &str) -> Option<i64> {
        self.natures
            .iter()
            .find(|(_, v)| v.as_str() == name)
            .map(|(k, _)| *k)
    }
    fn pve_nature(&self, pet: &Value) -> Value {
        let nid = pet.get("natureId").and_then(v_i64);
        let nstr = get_str(pet, "nature").unwrap_or("").trim();
        if !nstr.is_empty() && nstr != "踏实" {
            if let Some(id) = self.nature_id_by_name(nstr) {
                return json!(id);
            }
        }
        match nid {
            Some(30) | None => Value::Null,
            Some(n) => json!(n),
        }
    }

    fn pve_raw(&self, pet: &Value, ev: &Value) -> Value {
        let base = pet
            .get("baseConfId")
            .or_else(|| pet.get("base_conf_id"))
            .or_else(|| pet.get("form"))
            .cloned()
            .unwrap_or(Value::Null);
        // The wire `species`/`name` can be a nickname or a stale localized label.
        // The form id is authoritative for the current species name.
        let species = base
            .as_i64()
            .and_then(|id| self.pet_names.get(&id.to_string()).cloned())
            .or_else(|| get_str(pet, "species").map(str::to_owned))
            .or_else(|| get_str(pet, "petName").map(str::to_owned))
            .or_else(|| get_str(pet, "name").map(str::to_owned));
        let vk = pet
            .get("weightKnown")
            .or_else(|| ev.get("weightKnown"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let voice_k = pet
            .get("voiceKnown")
            .or_else(|| ev.get("voiceKnown"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let conf = pet
            .get("confId")
            .or_else(|| pet.get("conf_id"))
            .cloned()
            .unwrap_or(Value::Null);
        json!({
            "gid": null, "conf_id": conf, "base_conf_id": base, "name": species, "level": pet.get("level"),
            "nature": self.pve_nature(pet), "gender": pet.get("gender"), "height": pet.get("height"),
            "weight": if vk { pet.get("weight").cloned().unwrap_or(Value::Null) } else { Value::Null },
            "voice": if voice_k { pet.get("voice").cloned().unwrap_or(Value::Null) } else { Value::Null },
            "blood_id": pet.get("bloodId").or_else(|| pet.get("blood")).cloned().unwrap_or(Value::Null),
            "elements": pet.get("elements").cloned().unwrap_or_else(|| json!([])),
            "glassInfo": pet.get("glassInfo").cloned().unwrap_or(Value::Null)
        })
    }

    fn pve_record(&self, rid: &str, now: f64, raw: Value, pet: &Value, ev: &Value) -> Value {
        let stage = get_str(ev, "stage").unwrap_or("enter");
        let mut unit = json!({"path": [], "side": "enemy", "raw": raw, "all_tags": {}});
        if let Some(hp) = pet.get("hp") {
            unit["hp"] = hp.clone();
        }
        if let Some(hp) = pet.get("hpMax") {
            unit["hp_max"] = hp.clone();
        }
        if let Some(s) = pet.get("shield") {
            unit["shield"] = s.clone();
        }
        if let Some(s) = pet.get("shieldMax") {
            unit["shield_max"] = s.clone();
        }
        let names = self.guess_names(
            pet.get("guess")
                .or_else(|| pet.get("candidates"))
                .or_else(|| ev.get("guess"))
                .unwrap_or(&Value::Null),
        );
        let mut rec = json!({
            "id": rid, "ts": ts_hms(now), "plain_len": 0, "is_long": false, "rev": 1, "revealed": true,
            "started_at": now, "ended_at": null, "settled": false,
            "enemy_gid": null, "enemy_conf_id": unit["raw"].get("conf_id"), "self_gids": [],
            "units": [unit], "shield_break": pet_shield_break(&raw), "species_hint": unit["raw"].get("name"), "battle_kind": "pve", "in_battle": true,
            "event_kind": format!("pve_battle:{}", stage), "pve_id": ev.get("id"),
        });
        if !names.is_empty() {
            rec["species_candidates"] = json!(names);
        }
        rec
    }

    fn pve_battle(&mut self, ev: &Value, at_override: Option<f64>, now: f64) {
        let stage = get_str(ev, "stage").unwrap_or("enter").to_lowercase();
        let at_ms = get_i64(ev, "atMs")
            .or_else(|| get_f64(ev, "time").map(|t| (t * 1000.0) as i64))
            .unwrap_or((now * 1000.0) as i64);
        let evnow = at_override.unwrap_or(at_ms as f64 / 1000.0);
        let bid = ev.get("id").and_then(Value::as_str).map(str::to_string);
        let rid = format!(
            "v3-pve-{}",
            bid.clone().unwrap_or_else(|| at_ms.to_string())
        );
        let pet = ev.get("pet").cloned().unwrap_or_else(|| json!({}));
        if stage == "end" {
            if let Some(i) = self.find_pve_idx(bid.as_deref(), &rid) {
                let mut rec = self.battles[i].clone();
                if get_str(&rec, "battle_kind") == Some("dice")
                    && rec.get("settled").and_then(Value::as_bool) != Some(true)
                {
                    return;
                }
                if rec.get("settled").and_then(Value::as_bool) == Some(true)
                    && get_str(&rec, "event_kind") == Some("pve_battle:end")
                {
                    return;
                }
                rec["settled"] = json!(true);
                rec["in_battle"] = json!(false);
                rec["ended_at"] = json!(evnow);
                rec["event_kind"] = json!("pve_battle:end");
                let rrid = get_str(&rec, "id").unwrap_or("").to_string();
                self.close_active(Some(&rrid), evnow);
                self.upsert(rec);
                eprintln!(
                    "[v3] pve_battle end -> {}",
                    get_str(&pet, "species").unwrap_or("")
                );
            }
            return;
        }
        // Reject replayed PVE entries before linking overlapping PVE/dice
        // events. A stale entry must not overwrite the current dice pve_id.
        let previous = self.find_pve_idx(bid.as_deref(), &rid);
        if previous.is_some_and(|i| {
            self.battles[i]["settled"] == true || self.battles[i]["caught"].is_object()
        }) {
            return;
        }
        if let Some(ab) = self.active.clone() {
            if ab.kind == "dice" {
                if let Some(i) = self.find_idx(&ab.record_id) {
                    self.battles[i]["pve_id"] = ev.get("id").cloned().unwrap_or(Value::Null);
                }
                if let Some(id) = &bid {
                    if let Some(ab2) = &mut self.active {
                        ab2.pve_id = Some(id.clone());
                    }
                }
                return;
            }
        }
        if let Some(i) = previous {
            let mut rec = self.battles[i].clone();
            let raw = self.pve_raw(&pet, ev);
            rec["shield_break"] = pet_shield_break(&raw);
            rec["units"][0]["raw"] = raw.clone();
            rec["species_hint"] = raw.get("name").cloned().unwrap_or(Value::Null);
            rec["event_kind"] = json!(format!("pve_battle:{}", stage));
            rec["ended_at"] = Value::Null;
            rec["settled"] = json!(false);
            rec["in_battle"] = json!(true);
            let names = self.guess_names(
                pet.get("guess")
                    .or_else(|| pet.get("candidates"))
                    .or_else(|| ev.get("guess"))
                    .unwrap_or(&Value::Null),
            );
            if !names.is_empty() {
                rec["species_candidates"] = json!(names);
            }
            if let Some(hp) = pet.get("hp") {
                rec["units"][0]["hp"] = hp.clone();
            }
            self.upsert(rec);
            return;
        }
        let raw = self.pve_raw(&pet, ev);
        let mut rec = self.pve_record(&rid, evnow, raw, &pet, ev);
        let (seq, trig, pat) = self.new_popup("enter", now);
        Self::attach_popup(&mut rec, seq, trig, pat);
        self.begin_battle("pve", &rid, evnow, bid, None);
        self.upsert(rec);
    }

    fn dice_raw(&self, body: &Value, ev: &Value) -> Value {
        // Both percentage fields are already on the tool's 0–100 scale.
        let voice = if body
            .get("voiceKnown")
            .or_else(|| ev.get("voiceKnown"))
            .and_then(Value::as_bool)
            == Some(false)
        {
            None
        } else {
            body.get("voice")
        };
        let form = body.get("form");
        let species = form
            .and_then(v_i64)
            .and_then(|id| self.pet_names.get(&id.to_string()).cloned())
            .or_else(|| get_str(body, "petName").map(str::to_owned))
            .or_else(|| get_str(body, "species").map(str::to_owned));
        json!({
            "gid": null, "conf_id": null, "base_conf_id": form, "name": species,
            "level": ev.get("level").or_else(|| body.get("level")), "nature": body.get("nature"), "gender": body.get("gender"),
            "height": body.get("height"), "weight": body.get("weight"), "voice": voice,
            "nature_name": body.get("natureName"), "height_pct":body.get("heightPct"),"weight_pct":body.get("weightPct"),
            "blood_id": body.get("blood"), "elements": body.get("elements").cloned().unwrap_or_else(|| json!([]))
        })
    }
    fn dice_shield_break(&self, body: &Value, raw: &Value) -> Value {
        let mut sb = json!({"base_conf_id": body.get("form"), "name": raw.get("name"), "height": body.get("height"), "weight": body.get("weight"), "voice": raw.get("voice")});
        apply_mutation_flags(&mut sb, get_i64(body, "mutation"), get_i64(body, "blood"));
        if truthy(body.get("shiny")) {
            sb["shiny"] = json!(true);
        }
        if truthy(body.get("colorful")) || truthy(body.get("colorful_true")) {
            sb["colorful"] = json!(true);
        }
        sb
    }
    fn dice_record(&self, rid: &str, now: f64, raw: Value, body: &Value, ev: &Value) -> Value {
        let mut unit = json!({"path": [], "side": "enemy", "raw": raw, "all_tags": {}});
        for (dst, src) in [
            ("hp", "hp"),
            ("shield", "shield"),
            ("shield_max", "shieldMax"),
        ] {
            if let Some(v) = ev.get(src) {
                unit[dst] = v.clone();
            }
        }
        json!({
            "id": rid, "ts": ts_hms(now), "plain_len": 0, "is_long": true, "rev": 1, "revealed": true,
            "started_at": now, "ended_at": null, "settled": false, "dice_at_ms": get_i64(ev,"atMs").unwrap_or((now * 1000.0).round() as i64),
            "enemy_gid": null, "enemy_conf_id": null, "self_gids": [], "units": [unit],
            "shield_break": self.dice_shield_break(body,&raw), "species_hint": raw.get("name"),
            "battle_kind": "dice", "in_battle": true, "event_kind": "dice_enter", "pet_state": "fighting",
            "dice": {"actor": ev.get("actor"), "level": ev.get("level").or_else(|| body.get("level")),
                     "drop": body.get("drop"), "form": body.get("form"), "guess": body.get("guess").cloned().unwrap_or_else(|| json!([])),
                     "source": ev.get("source").cloned().unwrap_or_else(|| json!("enter"))}
        })
    }

    fn active_dice(&self) -> Option<Value> {
        if let Some(ab) = &self.active {
            if ab.kind == "dice" {
                if let Some(b) = self.by_id(&ab.record_id) {
                    return Some(b);
                }
            }
        }
        if let Some(b) = self.battles.iter().find(|b| {
            get_str(b, "battle_kind") == Some("dice")
                && b.get("settled").and_then(Value::as_bool) != Some(true)
        }) {
            return Some(b.clone());
        }
        self.battles
            .iter()
            .find(|b| {
                get_str(b, "id").unwrap_or("").starts_with("v3-dice-")
                    && b.get("settled").and_then(Value::as_bool) != Some(true)
            })
            .cloned()
    }

    fn dice_enter(&mut self, ev: &Value, at: Option<f64>, now: f64) {
        let body = ev.get("body").cloned().unwrap_or_else(|| json!({}));
        let at_ms = get_i64(ev, "atMs").unwrap_or(((at.unwrap_or(now)) * 1000.0) as i64);
        let tnow = at.unwrap_or(at_ms as f64 / 1000.0);
        let names = self.guess_names(body.get("guess").unwrap_or(&Value::Null));
        let raw = self.dice_raw(&body, ev);
        let mut rec = self.active_dice();
        if let Some(existing) = &rec {
            if get_i64(existing, "dice_at_ms").is_some_and(|ms| at_ms.saturating_add(50) < ms)
                || (Self::same_battle(existing, at_ms)
                    && (existing["caught"].is_object() || existing["event_kind"] == "dice_reveal"))
            {
                return;
            }
        }
        if rec.as_ref().is_some_and(|r| !Self::same_battle(r, at_ms)) {
            // A missed end cannot cause the next encounter to inherit its catch.
            self.dice_settle(&Value::Null, Some(tnow), now);
            rec = None;
        }
        if let Some(ab) = &self.active {
            if ab.kind == "pve" {
                if let Some(r) = self.by_id(&ab.record_id) {
                    if r.get("settled").and_then(Value::as_bool) != Some(true) {
                        rec = Some(r);
                    } else {
                        rec = None;
                    }
                }
            }
        }
        let mut actor = ev.get("actor").cloned().unwrap_or(Value::Null);
        if actor.is_null() {
            actor = body.get("actor").cloned().unwrap_or(Value::Null);
        }
        if let Some(mut rec) = rec {
            rec["units"][0]["raw"] = raw;
            rec["shield_break"] = self.dice_shield_break(&body, &rec["units"][0]["raw"]);
            rec["species_hint"] = rec["units"][0]["raw"]["name"].clone();
            rec["is_long"] = json!(true);
            rec["battle_kind"] = json!("dice");
            rec["dice_at_ms"] = json!(at_ms);
            rec["event_kind"] = json!("dice_enter");
            rec["pet_state"] = json!("fighting");
            rec["species_candidates"] = json!(names);
            let level = ev
                .get("level")
                .cloned()
                .unwrap_or_else(|| body.get("level").cloned().unwrap_or(Value::Null));
            let source = ev.get("source").cloned().unwrap_or_else(|| json!("enter"));
            let dd = rec.get("dice").cloned().unwrap_or_else(|| json!({}));
            let mut dm = dd.as_object().cloned().unwrap_or_default();
            dm.insert("actor".into(), actor.clone());
            dm.insert("level".into(), level);
            dm.insert(
                "drop".into(),
                body.get("drop").cloned().unwrap_or(Value::Null),
            );
            dm.insert(
                "form".into(),
                body.get("form").cloned().unwrap_or(Value::Null),
            );
            dm.insert(
                "guess".into(),
                body.get("guess").cloned().unwrap_or_else(|| json!([])),
            );
            dm.insert("guess_names".into(), json!(names));
            dm.insert("source".into(), source);
            rec["dice"] = Value::Object(dm);
            apply_dice_prediction(&mut rec, ev, &body);
            for (dst, src) in [
                ("hp", "hp"),
                ("shield", "shield"),
                ("shield_max", "shieldMax"),
            ] {
                if let Some(v) = ev.get(src) {
                    rec["units"][0][dst] = v.clone();
                }
            }
            let rid = get_str(&rec, "id").unwrap_or("").to_string();
            if let Some(ab) = &mut self.active {
                ab.kind = "dice".into();
                ab.actor = Some(actor.clone());
                ab.record_id = rid.clone();
            }
            self.longqi_active = true;
            self.longqi_start = Some(tnow);
            self.upsert(rec);
            return;
        }
        let actor_s = actor
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| actor.to_string());
        let rid = format!("v3-dice-{}-{}", actor_s.trim_matches('"'), at_ms);
        let mut rec = self.dice_record(&rid, tnow, self.dice_raw(&body, ev), &body, ev);
        rec["dice"]["guess_names"] = json!(names);
        rec["species_candidates"] = json!(names);
        apply_dice_prediction(&mut rec, ev, &body);
        let (seq, trig, pat) = self.new_popup("enter", now);
        Self::attach_popup(&mut rec, seq, trig, pat);
        self.begin_battle("dice", &rid, tnow, None, Some(actor));
        self.longqi_active = true;
        self.longqi_start = Some(tnow);
        self.upsert(rec);
    }

    fn same_battle(b: &Value, want_ms: i64) -> bool {
        let bms = get_i64(b, "dice_at_ms")
            .unwrap_or_else(|| (get_f64(b, "started_at").unwrap_or(0.0) * 1000.0).round() as i64);
        bms.abs_diff(want_ms) <= 50
    }

    fn dice_reveal(&mut self, ev: &Value, at: Option<f64>, now: f64, allow_create: bool) -> bool {
        let body = ev.get("body").cloned().unwrap_or_else(|| json!({}));
        let tnow = at.unwrap_or(now);
        let at_ms = (tnow * 1000.0).round() as i64;
        let want_ms = get_i64(ev, "atMs");
        let mut rec = self.active_dice();
        if let Some(w) = want_ms {
            if rec
                .as_ref()
                .map(|r| !Self::same_battle(r, w))
                .unwrap_or(true)
            {
                rec = self
                    .battles
                    .iter()
                    .find(|b| get_str(b, "battle_kind") == Some("dice") && Self::same_battle(b, w))
                    .cloned();
            }
            if rec.is_none() && self.active.is_some() {
                return false;
            }
            if let Some(r) = &rec {
                if r.get("settled").and_then(Value::as_bool) == Some(true) {
                    return false;
                }
            }
        }
        if let Some(mut r) = rec {
            if r["caught"].is_object() {
                return false;
            }
            r["units"][0]["raw"] = self.dice_raw(&body, ev);
            r["shield_break"] = self.dice_shield_break(&body, &r["units"][0]["raw"]);
            // Reveal is authoritative: clear the pre-shield suspicion; confirmed shiny/colorful now lives in shield_break.
            if let Some(o) = r.as_object_mut() {
                o.remove("mutation_pred");
                o.remove("suspected");
            }
            r["species_hint"] = body.get("petName").cloned().unwrap_or(Value::Null);
            r["revealed"] = json!(true);
            r["species_candidates"] = json!([]);
            r["event_kind"] = json!("dice_reveal");
            r["pet_state"] = json!("shield_broken");
            r["battle_kind"] = json!("dice");
            let mut dd = r.get("dice").cloned().unwrap_or_else(|| json!({}));
            if let Some(dm) = dd.as_object_mut() {
                if let Some(s) = ev.get("source") {
                    dm.insert("source".into(), s.clone());
                }
                if let Some(l) = ev.get("level") {
                    dm.insert("level".into(), l.clone());
                }
                if let Some(d) = body.get("drop") {
                    dm.insert("drop".into(), d.clone());
                }
                dm.insert(
                    "form".into(),
                    body.get("form").cloned().unwrap_or(Value::Null),
                );
                dm.insert("guess_names".into(), json!([]));
            }
            r["dice"] = dd;
            for (dst, src) in [
                ("hp", "hp"),
                ("shield", "shield"),
                ("shield_max", "shieldMax"),
            ] {
                if let Some(v) = ev.get(src) {
                    r["units"][0][dst] = v.clone();
                }
            }
            self.upsert(r);
            return true;
        }
        if !allow_create {
            return false;
        }
        let rid = format!("v3-dice-reveal-{}", at_ms);
        let mut r = self.dice_record(&rid, tnow, self.dice_raw(&body, ev), &body, ev);
        r["event_kind"] = json!("dice_reveal");
        r["species_candidates"] = json!([]);
        self.upsert(r);
        true
    }

    fn dice_settle(&mut self, ev: &Value, at: Option<f64>, now: f64) {
        let end = at.unwrap_or(now);
        if let Some(mut rec) = self.active_dice() {
            // Real v3.1.4 dice_settle reuses the enter timestamp. A replay
            // for an earlier encounter must never close the new one.
            if get_i64(ev, "atMs")
                .filter(|ms| *ms > 0)
                .is_some_and(|ms| !Self::same_battle(&rec, ms))
                || get_f64(&rec, "started_at").is_some_and(|start| end < start)
            {
                return;
            }
            rec["settled"] = json!(true);
            rec["in_battle"] = json!(false);
            rec["ended_at"] = json!(end);
            rec["event_kind"] = json!("dice_settle");
            // An unconfirmed suspicion must not persist as a gold border after the battle ends.
            if let Some(o) = rec.as_object_mut() {
                o.remove("mutation_pred");
                o.remove("suspected");
            }
            if let Some(start) = get_f64(&rec, "started_at") {
                self.longqi_intervals.push((start, end.max(start)));
            }
            let rid = get_str(&rec, "id").unwrap_or("").to_string();
            self.close_active(
                Some(&rid),
                end.max(get_f64(&rec, "started_at").unwrap_or(end)),
            );
            self.upsert(rec);
        }
        self.longqi_active = false;
        self.longqi_start = None;
    }

    /// The actual pet_acquired payload often carries a nickname and
    /// base_conf_id without a species field.
    fn captured_species<'a>(&'a self, pet: &'a Value) -> Option<&'a str> {
        get_i64(pet, "base_conf_id")
            .or_else(|| get_i64(pet, "baseConfId"))
            .or_else(|| get_i64(pet, "form"))
            .and_then(|id| self.pet_names.get(&id.to_string()).map(String::as_str))
            .or_else(|| get_str(pet, "species").filter(|s| !s.trim().is_empty()))
            .or_else(|| get_str(pet, "petName").filter(|s| !s.trim().is_empty()))
            .or_else(|| get_str(pet, "name").filter(|s| !s.trim().is_empty()))
    }

    fn wild_upsert(&mut self, pet: &Value, at: f64, kind: &str) -> bool {
        let Some(gid) = get_i64(pet, "gid") else {
            return false;
        };
        let species = self.captured_species(pet).map(str::to_owned);
        let stat_list = pet_stat_list(pet);
        let bonus_stats: Vec<Value> = stat_list
            .iter()
            .filter(|s| s.get("bonus").and_then(Value::as_bool) == Some(true))
            .filter_map(|s| s.get("name").cloned())
            .collect();
        let raw = json!({
            "gid": gid, "conf_id": pet.get("conf_id"), "base_conf_id": pet.get("base_conf_id").or_else(|| pet.get("baseConfId")),
            "name": species, "level": pet.get("level"), "nature": pet.get("nature"), "gender": pet.get("gender"),
            "height": pet.get("height"), "weight": pet.get("weight"), "voice": pet.get("voice"),
            "blood_id": pet.get("blood"), "mutation_type": pet.get("mutation"),
            "talent_rank": pet.get("talent_rank"), "stat_list": stat_list,
            "elements": pet.get("elements").cloned().unwrap_or_else(|| json!([])),
        });
        let mut sb = json!({
            "base_conf_id": pet.get("base_conf_id").or_else(|| pet.get("baseConfId")),
            "name": species, "height": pet.get("height"), "weight": pet.get("weight"), "voice": pet.get("voice"),
        });
        apply_mutation_flags(&mut sb, get_i64(pet, "mutation"), get_i64(pet, "blood"));
        if truthy(pet.get("shiny")) {
            sb["shiny"] = json!(true);
        }
        if truthy(pet.get("colorful")) {
            sb["colorful"] = json!(true);
        }
        let existing = self
            .wild_captures
            .iter()
            .position(|w| get_i64(w, "gid") == Some(gid));
        let (seq, captured_at, rev, event_seq, source_seq) = if let Some(pos) = existing {
            let old = self.wild_captures.remove(pos);
            (
                get_i64(&old, "capture_seq").unwrap_or(0) as u64,
                get_f64(&old, "captured_at").unwrap_or(at),
                get_i64(&old, "rev").unwrap_or(0) + 1,
                old["capture_event_seq"].clone(),
                old["caught"]["seq"].clone(),
            )
        } else {
            if kind != "pet_acquired" {
                return false;
            }
            self.wild_seq += 1;
            self.seq += 1;
            self.capture_event_seq += 1;
            (
                self.wild_seq,
                at,
                1,
                json!(self.capture_event_seq),
                json!(self.seq),
            )
        };
        let rid = format!("wild-{}", gid);
        self.wild_update_seq += 1;
        let rec = json!({
            "id": rid, "gid": gid, "event_kind": "wild_capture", "battle_kind": "outside", "outside_capture": true,
            "update_seq": self.wild_update_seq,
            "captured_at": captured_at, "updated_at": at, "capture_seq": seq, "capture_event_seq":event_seq,
            "pet_state": "caught", "in_battle": false, "settled": true, "revealed": true, "is_long": false,
            "started_at": captured_at, "ended_at": captured_at, "ts": ts_hms(captured_at), "plain_len": 0, "rev": rev,
            "captured_in_longqi": false, "species_hint": species, "enemy_gid": gid, "enemy_conf_id": pet.get("conf_id"),
            "units": [{"path": [], "side": "enemy", "raw": raw, "all_tags": {}}], "shield_break": sb,
            "caught": {"seq": source_seq, "ts": ts_hms(captured_at), "op": "v3:pet_acquired", "name": "pet_acquired",
                "battle_id": null, "enemy_gid": gid, "matched_by": "wild-capture", "confirmed": true,
                "bonus_stats": bonus_stats, "talent_rank": pet.get("talent_rank"), "pet": pet, "note": ""}
        });
        self.wild_captures.insert(0, rec);
        self.version += 1;
        true
    }

    fn find_capture_idx(&self, gid: i64) -> Option<usize> {
        self.battles.iter().position(|b| {
            let has_caught = b.get("caught").map(|c| c.is_object()).unwrap_or(false);
            has_caught
                && (get_i64(b, "enemy_gid") == Some(gid)
                    || b.get("caught")
                        .and_then(|c| c.get("enemy_gid"))
                        .and_then(v_i64)
                        == Some(gid)
                    || get_i64(&b["caught"]["pet"], "gid") == Some(gid)
                    || first_raw(b).and_then(|r| get_i64(r, "gid")) == Some(gid))
        })
    }
    /// A delayed capture may arrive after the end event. Compare the actual
    /// form and known measurements, never just a timestamp or a nickname.
    fn capture_matches(&self, battle: &Value, pet: &Value) -> bool {
        let Some(raw) = first_raw(battle) else {
            return false;
        };
        let base = get_i64(pet, "base_conf_id").or_else(|| get_i64(pet, "baseConfId"));
        let enemy_base = get_i64(raw, "base_conf_id");
        let species = self.captured_species(pet);
        let enemy = get_str(raw, "name").or_else(|| get_str(battle, "species_hint"));
        let mut matched_measurements = 0;
        for field in ["height", "weight", "voice"] {
            if let (Some(before), Some(after)) = (get_i64(raw, field), get_i64(pet, field)) {
                if before != after {
                    return false;
                }
                matched_measurements += 1;
            }
        }
        if get_str(battle, "battle_kind") == Some("dice")
            && (enemy_base == Some(9006)
                || enemy == Some("龙棋士")
                || (enemy_base.is_none() && enemy.is_none()))
        {
            // The 9006 shell has a different ID from the captured pet. Guess
            // lists can contain either numbers, objects or localized names.
            let guessed_id = base.is_some_and(|id| {
                battle["dice"]["guess"].as_array().is_some_and(|guess| {
                    guess.iter().any(|v| {
                        v_i64(v)
                            .or_else(|| get_i64(v, "id"))
                            .or_else(|| get_i64(v, "form"))
                            == Some(id)
                    })
                })
            });
            let guessed_name = species.is_some_and(|name| {
                battle["species_candidates"]
                    .as_array()
                    .is_some_and(|v| v.iter().any(|candidate| candidate.as_str() == Some(name)))
            });
            let has_guesses = battle["species_candidates"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
                || battle["dice"]["guess"]
                    .as_array()
                    .is_some_and(|v| !v.is_empty());
            return guessed_id || guessed_name || (!has_guesses && matched_measurements >= 2);
        }
        match (base, enemy_base) {
            (Some(a), Some(b)) => a == b,
            _ => species.is_some() && species == enemy,
        }
    }

    fn find_capture_target(&self, pet: &Value, at: f64) -> Option<usize> {
        if let Some(active) = &self.active {
            if at >= active.start && at <= active.start + ACTIVE_STALE_SEC {
                if let Some(i) = self.find_idx(&active.record_id) {
                    let b = &self.battles[i];
                    if !b["caught"].is_object() && self.capture_matches(b, pet) {
                        return Some(i);
                    }
                }
            }
        }
        // Only a closed encounter with a real end timestamp is eligible.
        // Wrapper time, not receipt time or the frozen dice atMs, sets the limit.
        self.battles
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                if b["caught"].is_object()
                    || !matches!(get_str(b, "battle_kind"), Some("dice" | "pve"))
                {
                    return None;
                }
                let start = get_f64(b, "started_at")?;
                let end = get_f64(b, "ended_at")?;
                if at < start || at > end + 60. || !self.capture_matches(b, pet) {
                    return None;
                }
                Some((i, start))
            })
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(i, _)| i)
    }

    /// Update the existing battle/captured card in place: 战斗中 → 破盾 → 已捕捉, without adding a duplicate row.
    fn merge_capture_into(
        &mut self,
        idx: usize,
        pet: &Value,
        at: f64,
        kind: &str,
        gid: i64,
    ) -> bool {
        let Some(mut rec) = self.battles.get(idx).cloned() else {
            return false;
        };
        let species = self.captured_species(pet).map(str::to_owned);
        let stat_list = pet_stat_list(pet);
        let bonus_stats: Vec<Value> = stat_list
            .iter()
            .filter(|s| s.get("bonus").and_then(Value::as_bool) == Some(true))
            .filter_map(|s| s.get("name").cloned())
            .collect();
        let raw = json!({
            "gid": gid, "conf_id": pet.get("conf_id"), "base_conf_id": pet.get("base_conf_id").or_else(|| pet.get("baseConfId")),
            "name": species, "level": pet.get("level"), "nature": pet.get("nature"), "gender": pet.get("gender"),
            "height": pet.get("height"), "weight": pet.get("weight"), "voice": pet.get("voice"),
            "blood_id": pet.get("blood"), "mutation_type": pet.get("mutation"),
            "talent_rank": pet.get("talent_rank"), "stat_list": stat_list,
            "elements": pet.get("elements").cloned().unwrap_or_else(|| json!([])),
        });
        let mut sb = json!({
            "base_conf_id": pet.get("base_conf_id").or_else(|| pet.get("baseConfId")),
            "name": species, "height": pet.get("height"), "weight": pet.get("weight"), "voice": pet.get("voice"),
        });
        apply_mutation_flags(&mut sb, get_i64(pet, "mutation"), get_i64(pet, "blood"));
        if truthy(pet.get("shiny")) {
            sb["shiny"] = json!(true);
        }
        if truthy(pet.get("colorful")) {
            sb["colorful"] = json!(true);
        }
        let existing = rec["caught"].is_object();
        if !existing {
            self.seq += 1;
            self.capture_event_seq += 1;
            rec["captured_at"] = json!(at);
        } else if rec["captured_at"].is_null() && rec["popup_trigger"] == "capture" {
            rec["captured_at"] = rec["popup_at"].clone();
        }
        let rid = get_str(&rec, "id").unwrap_or("").to_string();
        let in_lq =
            get_str(&rec, "battle_kind") == Some("dice") || rec["captured_in_longqi"] == true;
        let raw_before = first_raw(&rec).unwrap_or(&Value::Null);
        let mut raw = raw;
        if get_str(pet, "species").is_none_or(|s| s.is_empty())
            && get_i64(raw_before, "base_conf_id") != Some(9006)
            && get_str(raw_before, "name").is_some_and(|s| !s.is_empty())
            && raw["base_conf_id"] == raw_before["base_conf_id"]
        {
            raw["name"] = raw_before["name"].clone();
            sb["name"] = raw["name"].clone();
        }
        for key in [
            "nature",
            "height",
            "weight",
            "voice",
            "base_conf_id",
            "level",
            "gender",
        ] {
            if raw[key].is_null() && !(key == "base_conf_id" && raw_before[key] == 9006) {
                raw[key] = raw_before[key].clone();
            }
        }
        for (field, derived) in [
            ("nature", "nature_name"),
            ("height", "height_pct"),
            ("weight", "weight_pct"),
        ] {
            if raw[field] == raw_before[field] && !raw_before[derived].is_null() {
                raw[derived] = raw_before[derived].clone();
            }
        }
        if raw["elements"].as_array().is_none_or(Vec::is_empty) && raw_before["elements"].is_array()
        {
            raw["elements"] = raw_before["elements"].clone();
        }
        if rec["units"].as_array().is_none_or(Vec::is_empty) {
            rec["units"] = json!([{"path":[], "side":"enemy","all_tags":{}}]);
        }
        rec["units"][0]["raw"] = raw;
        rec["species_candidates"] = json!([]);
        rec["shield_break"] = sb;
        rec["species_hint"] = rec["units"][0]["raw"]["name"].clone();
        rec["enemy_gid"] = json!(gid);
        rec["enemy_conf_id"] = pet.get("conf_id").cloned().unwrap_or(Value::Null);
        rec["revealed"] = json!(true);
        rec["in_battle"] = json!(false);
        rec["pet_state"] = json!("caught");
        rec["captured_in_longqi"] = json!(in_lq);
        let old_caught = rec["caught"].take();
        rec["caught"] = json!({
            "seq": self.seq, "ts": ts_hms(at), "op": format!("v3:{}", kind), "name": kind,
            "battle_id": rid, "enemy_gid": gid, "matched_by": "rust-merge", "confirmed": true,
            "bonus_stats": bonus_stats, "talent_rank": pet.get("talent_rank"),
            "capture_event_seq": self.capture_event_seq,
            "pet": pet, "note": ""
        });
        if let Some(o) = rec.as_object_mut() {
            o.remove("mutation_pred");
            o.remove("suspected");
        }
        if existing {
            for key in ["seq", "ts", "capture_event_seq", "matched_by", "op", "name"] {
                rec["caught"][key] = old_caught[key].clone();
            }
        } else {
            let (seq, trig, pat) = self.new_popup("capture", at);
            Self::attach_popup(&mut rec, seq, trig, pat);
        }
        self.upsert(rec);
        true
    }

    fn handle_pet(&mut self, inner: &Value, at: f64, kind: &str) {
        let Some(pet) = inner.get("pet") else { return };
        let Some(gid) = get_i64(pet, "gid") else {
            return;
        };
        // Replayed pet_acquired and later pet_changed always stay with their
        // original record, even during a different fight or with recording off.
        if let Some(idx) = self.find_capture_idx(gid) {
            let merged = refreshed_pet(&self.battles[idx], pet);
            self.merge_capture_into(idx, &merged, at, kind, gid);
            return;
        }
        if let Some(old) = self
            .wild_captures
            .iter()
            .find(|w| get_i64(w, "gid") == Some(gid))
        {
            let merged = refreshed_pet(old, pet);
            self.wild_upsert(&merged, at, kind);
            return;
        }
        if kind != "pet_acquired" {
            return;
        }
        if let Some(idx) = self.find_capture_target(pet, at) {
            self.merge_capture_into(idx, pet, at, kind, gid);
        } else if self.capture_outside_enabled {
            self.wild_upsert(pet, at, kind);
        }
    }
    pub fn handle(&mut self, ev: &Value, now: f64) {
        let Some(kind) = get_str(ev, "kind") else {
            return;
        };
        let at_ev = event_at(ev);
        let stale = at_ev
            .map(|a| (now - a).abs() > STALE_REPLAY_SEC)
            .unwrap_or(false);
        if stale {
            let inner = ev.get("event").cloned().unwrap_or_else(|| json!({}));
            match kind {
                "dice_settle" => self.dice_settle(&inner, at_ev, now),
                "dice_reveal" => {
                    let _ = self.dice_reveal(&inner, at_ev, now, false);
                }
                "pve_battle"
                    if get_str(&inner, "stage")
                        .unwrap_or("")
                        .eq_ignore_ascii_case("end") =>
                {
                    self.pve_battle(&inner, at_ev, now);
                }
                _ => {}
            }
            self.last_event = now;
            return;
        }
        let inner = ev.get("event").cloned().unwrap_or_else(|| json!({}));
        match kind {
            "pve_battle" => self.pve_battle(&inner, at_ev, now),
            "dice_enter" => self.dice_enter(&inner, at_ev, now),
            "dice_reveal" => {
                let _ = self.dice_reveal(&inner, at_ev, now, true);
            }
            "dice_settle" => self.dice_settle(&inner, at_ev, now),
            "pet_acquired" | "pet_changed" => self.handle_pet(&inner, at_ev.unwrap_or(now), kind),
            _ => {}
        }
        self.last_event = now;
    }
}

/// JSON pointer-ish helpers used by server/tests.
pub fn battle_field<'a>(b: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    let mut v = b;
    for k in keys {
        v = v.get(*k)?;
    }
    Some(v)
}
pub fn first_raw(b: &Value) -> Option<&Value> {
    b.get("units")?.as_array()?.first()?.get("raw")
}

#[cfg(test)]
mod species_name_tests {
    use super::*;

    #[test]
    fn handbook_forms_override_petbase_and_legacy_names() {
        let root = std::env::temp_dir().join(format!("roco-handbook-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let tables = root.join("config/tables");
        let api = root.join("v315_api");
        std::fs::create_dir_all(&tables).unwrap();
        std::fs::create_dir_all(&api).unwrap();
        std::fs::write(
            api.join("api_handbook.json"),
            r#"{"handbook":[{"name":"乐乐鲨","forms":[{"petbaseId":3805,"name":"乐乐鲨·新名"},{"petbaseId":123456,"name":"新精灵"}]},{"name":"圣光迪莫","petbaseIds":[5025]}]}"#,
        )
        .unwrap();
        let mut names = HashMap::from([("3805".to_string(), "旧表名".to_string())]);
        assert_eq!(apply_handbook_names(&tables, &mut names), 3);
        assert_eq!(names["3805"], "乐乐鲨·新名");
        assert_eq!(names["123456"], "新精灵");
        assert_eq!(names["5025"], "圣光迪莫");
        // petbase fallback is retained for ids absent from the handbook.
        assert_eq!(names.get("999"), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn base_id_overrides_nicknames_or_stale_wire_names_everywhere() {
        let mut s = State::new();
        s.pet_names.insert("3805".into(), "乐乐鲨".into());
        s.pet_names.insert("5025".into(), "圣光迪莫".into());
        let caught = json!({"species": "玩家昵称", "name": "玩家昵称", "base_conf_id": 3805});
        assert_eq!(s.captured_species(&caught), Some("乐乐鲨"));
        // High-form pets whose wire name may lag behind the current text still use the table.
        let evolved = json!({"petName": "旧译名", "form": 5025});
        assert_eq!(s.captured_species(&evolved), Some("圣光迪莫"));
        let raw = s.pve_raw(
            &json!({"species": "玩家昵称", "baseConfId": 3805, "level": 10}),
            &json!({}),
        );
        assert_eq!(raw["name"], "乐乐鲨");
        let raw = s.dice_raw(
            &json!({"petName": "玩家昵称", "form": 3805, "level": 10}),
            &json!({}),
        );
        assert_eq!(raw["name"], "乐乐鲨");
        let rec = s.dice_record(
            "v3-dice-test",
            1.0,
            raw,
            &json!({"petName": "玩家昵称", "form": 3805}),
            &json!({}),
        );
        assert_eq!(rec["species_hint"], "乐乐鲨");
        assert_eq!(rec["shield_break"]["name"], "乐乐鲨");
        // Unknown forms (e.g. the mimic shell) still fall back to the wire name.
        let raw = s.pve_raw(
            &json!({"species": "龙棋士", "baseConfId": 9006, "level": 10}),
            &json!({}),
        );
        assert_eq!(raw["name"], "龙棋士");
    }
}
