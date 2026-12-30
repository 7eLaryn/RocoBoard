//! Stateful adaptive presentation for the GPUI overlay (standard card, compact wild-capture list, battle supplementary row).
use super::{evaluate_watch, slim_battle, Tables};
use crate::policy::RuntimeSettings;
use crate::watch::WatchConfig;
use battle_core::State;
use serde_json::{json, Value};

const LIST_CAP: usize = 6;

#[derive(Clone)]
struct Entry {
    row: Value,
    entered: f64,
    ttl: f64,
}
impl Entry {
    // Keep the original list admission time through pet_changed and rule edits.
    // A promotion can extend the deadline once, never reset it on every update.
    fn expires(&self) -> f64 {
        self.entered + self.ttl * if full_hit(&self.row) { 2. } else { 1. }
    }
}
#[derive(Clone)]
struct Hold {
    row: Value,
    until: f64,
}

#[derive(Default)]
pub struct OverlayPresenter {
    // Retain only the encounter being presented. Falling back to the first
    // history row can replay an unrelated catch after a list times out.
    battle_id: Option<String>,
    last_battle_popup: i64,
    last_wild_seq: u64,
    last_wild_update_seq: u64,
    in_list: bool,
    rows: Vec<Entry>,
    last_wild_arrival: Option<f64>,
    last_wild_row: Option<Value>,
    normal_wild: Option<Value>,
    hold: Option<Hold>,
    /// Until this capture timestamp, arrivals during a mutation dwell are suppressed even if polled late.
    gate_until: f64,
    /// Battle entered directly from an on-screen wild-capture list: show only that battle's card for its whole lifetime.
    battle_only_id: Option<String>,
}

impl OverlayPresenter {
    pub fn for_state(s: &State) -> Self {
        Self {
            battle_id: s.active.as_ref().map(|a| a.record_id.clone()),
            last_battle_popup: s.popup_seq,
            last_wild_seq: s.wild_seq,
            last_wild_update_seq: s.wild_update_seq,
            ..Self::default()
        }
    }
    fn normalize(b: &Value, tables: &Tables, watch: &WatchConfig) -> Value {
        let mut row = slim_battle(b, tables);
        row["watch_eval"] = evaluate_watch(watch, &row);
        row
    }
    /// Keep already displayed wild rows in sync when the user edits a watch
    /// rule, preserving their original popup and list admission timestamps.
    pub fn refresh_watch(&mut self, watch: &WatchConfig) {
        for row in self
            .rows
            .iter_mut()
            .map(|e| &mut e.row)
            .chain(self.normal_wild.iter_mut())
            .chain(self.last_wild_row.iter_mut())
            .chain(self.hold.iter_mut().map(|h| &mut h.row))
        {
            row["watch_eval"] = evaluate_watch(watch, row);
        }
    }
    fn clear_list(&mut self) {
        self.in_list = false;
        self.rows.clear();
        self.last_wild_arrival = None;
        self.last_wild_row = None;
    }
    fn add_entry(&mut self, mut row: Value, now: f64, ttl: f64, force: bool) {
        if !force && !eligible_list(&row) {
            return;
        }
        if let Some(seq) = row.get("capture_seq").and_then(Value::as_u64) {
            row["popup_seq"] = json!(seq);
            row["popup_trigger"] = json!("wild_capture");
            row["popup_at"] = json!(now);
        }
        self.rows.retain(|e| e.expires() > now);
        let entry = Entry {
            row,
            entered: now,
            ttl,
        };
        if self.rows.len() < LIST_CAP {
            self.rows.push(entry);
            return;
        }
        // Ties evict the oldest eligible row. Six protected rows leave the
        // newcomer in history only, even when it is itself a complete match.
        let Some((weak_idx, weakest)) = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, e)| !full_hit(&e.row))
            .min_by_key(|(_, e)| priority(&e.row))
        else {
            return;
        };
        if full_hit(&entry.row) || priority(&entry.row) >= priority(&weakest.row) {
            self.rows.remove(weak_idx);
            self.rows.push(entry);
        }
    }
    fn process_wild(
        &mut self,
        mut row: Value,
        captured_at: f64,
        now: f64,
        settings: &RuntimeSettings,
    ) {
        row["popup_seq"] = json!(row.get("capture_seq").and_then(Value::as_u64).unwrap_or(0));
        row["popup_trigger"] = json!("wild_capture");
        row["popup_at"] = json!(now);
        // Compare the capture's own timestamp to the dwell window: a delayed poll must not leak arrivals.
        if captured_at < self.gate_until {
            return; // All captures during a mutation standard card are omitted from the overlay only.
        }
        let has_mutation = row
            .get("mutation_tags")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if has_mutation {
            self.clear_list();
            self.normal_wild = None;
            let until = captured_at + settings.overlay_auto_hide_secs;
            self.gate_until = until;
            self.hold = Some(Hold { row, until });
            return;
        }
        let gap_trigger = self
            .last_wild_arrival
            .map(|prev| captured_at - prev <= settings.capture_entry_secs + 1e-6)
            .unwrap_or(false);
        if self.in_list {
            let expired_mode = self
                .last_wild_arrival
                .map(|prev| captured_at - prev > settings.capture_exit_secs)
                .unwrap_or(false);
            if expired_mode && !self.rows.iter().any(|e| full_hit(&e.row)) {
                self.clear_list();
                self.normal_wild = Some(row.clone());
                self.last_wild_arrival = Some(captured_at);
                self.last_wild_row = Some(row);
                return;
            }
            self.last_wild_arrival = Some(captured_at);
            self.add_entry(row, now, settings.capture_row_secs, false);
            return;
        }
        if gap_trigger {
            // Entering list mode: bring the first (already shown as standard) card into the list as well.
            self.in_list = true;
            self.normal_wild = None;
            let previous = self.last_wild_row.take();
            if let Some(prev) = previous {
                self.add_entry(prev, now, settings.capture_row_secs, true);
            }
            self.last_wild_arrival = Some(captured_at);
            self.add_entry(row, now, settings.capture_row_secs, false);
        } else {
            self.normal_wild = Some(row.clone());
            self.last_wild_arrival = Some(captured_at);
            self.last_wild_row = Some(row);
        }
    }
    fn preserve_popup(old: &Value, mut row: Value) -> Value {
        for k in ["popup_seq", "popup_trigger", "popup_at"] {
            if let Some(v) = old.get(k) {
                row[k] = v.clone();
            }
        }
        row
    }
    fn refresh_wild(
        &mut self,
        mut row: Value,
        updated_at: f64,
        now: f64,
        settings: &RuntimeSettings,
    ) {
        let id = row.get("id").cloned().unwrap_or(Value::Null);
        let has_mutation = row
            .get("mutation_tags")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        if let Some(h) = &mut self.hold {
            if h.row.get("id") == Some(&id) {
                if now < h.until || updated_at < h.until {
                    h.row = Self::preserve_popup(&h.row, row);
                }
                return;
            }
        }
        let captured_at = row
            .get("captured_at")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let recent =
            now - captured_at <= settings.capture_exit_secs.max(settings.capture_row_secs) + 1.0;
        let is_displayed = self.normal_wild.as_ref().and_then(|n| n.get("id")) == Some(&id)
            || self.rows.iter().any(|e| e.row.get("id") == Some(&id));
        // A late pet_changed for old/history records must not pop them onto the overlay again.
        if !recent && !is_displayed {
            return;
        }
        if updated_at < self.gate_until {
            return;
        }
        if has_mutation {
            self.clear_list();
            self.normal_wild = None;
            // A pet_changed that newly reveals a mutation must count as a fresh popup for overlay timers.
            row["popup_seq"] = json!((now * 1000.0) as i64);
            row["popup_trigger"] = json!("wild_refresh");
            row["popup_at"] = json!(now);
            let until = updated_at + settings.overlay_auto_hide_secs;
            self.gate_until = until;
            self.hold = Some(Hold { row, until });
            return;
        }
        if let Some(n) = &self.normal_wild {
            if n.get("id") == Some(&id) {
                let merged = Self::preserve_popup(n, row);
                self.normal_wild = Some(merged.clone());
                if self.last_wild_row.as_ref().and_then(|r| r.get("id")) == Some(&id) {
                    self.last_wild_row = Some(merged);
                }
                return;
            }
        }
        if let Some(e) = self.rows.iter_mut().find(|e| e.row.get("id") == Some(&id)) {
            e.row = Self::preserve_popup(&e.row, row);
            return;
        }
        if self.in_list && now < captured_at + settings.capture_row_secs {
            // Previously filtered-out captures may qualify after pet_changed reveals a medal/bonus.
            // A prolonged list must not re-admit an expired entry on each refresh.
            self.add_entry(row, now, settings.capture_row_secs, false);
        }
    }
    fn tick(&mut self, now: f64, settings: &RuntimeSettings) {
        self.rows.retain(|e| e.expires() > now);
        if self.in_list {
            if self
                .last_wild_arrival
                .is_some_and(|prev| now >= prev + settings.capture_exit_secs)
            {
                // Consume the idle deadline so the cache can wait for expiry.
                self.last_wild_arrival = None;
            }
            if self.last_wild_arrival.is_none() {
                // Recheck after rule edits too. A demoted row should not remain
                // visible if the normal idle exit already passed.
                self.rows.retain(|e| full_hit(&e.row));
                if self.rows.is_empty() {
                    self.clear_list();
                }
            }
        }
        if self.hold.as_ref().map(|h| now >= h.until).unwrap_or(false) {
            if let Some(h) = self.hold.take() {
                // Keep the finished wild card as the stable fallback while it fades out. Falling back to
                // an older battle here would change popup_seq and could re-open the overlay unexpectedly.
                self.normal_wild = Some(h.row.clone());
                self.last_wild_row = Some(h.row);
            }
        }
    }
    /// An unchanged core version can still have a time-driven transition.
    /// Keep this in sync with `tick` so a cached frame cannot outlive a row.
    pub fn next_change(&self, settings: &RuntimeSettings) -> f64 {
        let hold = self.hold.as_ref().map(|h| h.until);
        let idle = self
            .last_wild_arrival
            .filter(|_| self.in_list)
            .map(|t| t + settings.capture_exit_secs);
        self.rows
            .iter()
            .map(Entry::expires)
            .chain(hold)
            .chain(idle)
            .fold(f64::INFINITY, f64::min)
    }
    /// Ingest new core events and build the complete overlay presentation in one response.
    pub fn compose(
        &mut self,
        core: &State,
        tables: &Tables,
        watch: &WatchConfig,
        settings: &RuntimeSettings,
        now: f64,
    ) -> Value {
        self.tick(now, settings);
        // Entering any battle exits list mode immediately and discards every displayed wild row.
        let in_battle_now = core.active.is_some();
        let fresh_battle = core.popup_seq != self.last_battle_popup;
        self.last_battle_popup = core.popup_seq;
        if let Some(active) = &core.active {
            let id = active.record_id.clone();
            self.battle_id = Some(id.clone());
            if self.battle_only_id.as_deref() != Some(id.as_str()) {
                let had_wild_list = self.in_list || !self.rows.is_empty();
                // A battle interrupting the compact wild list shows current battle data only; no previous-battle strip.
                self.battle_only_id = if had_wild_list { Some(id) } else { None };
            }
            self.clear_list();
            self.normal_wild = None;
            self.hold = None;
            self.gate_until = 0.0;
        } else {
            self.battle_only_id = None;
            if fresh_battle {
                if let Some(front) = core
                    .battles
                    .iter()
                    .find(|b| b["popup_seq"] == core.popup_seq)
                {
                    self.battle_id = front["id"].as_str().map(str::to_owned);
                    self.clear_list();
                    self.normal_wild = None;
                    self.hold = None;
                    self.gate_until = 0.;
                }
            }
        }
        // New and updated wild records are inserted at the front by wild_upsert.
        let mut fresh: Vec<&Value> = core
            .wild_captures
            .iter()
            .take_while(|w| {
                w.get("update_seq").and_then(Value::as_u64).unwrap_or(0) > self.last_wild_update_seq
            })
            .collect();
        // A pet_changed can move an earlier capture ahead of a newer one
        // before the next poll. Process new captures in capture order first.
        let previous_seq = self.last_wild_seq;
        fresh.sort_by_key(|w| {
            let seq = w["capture_seq"].as_u64().unwrap_or(0);
            if seq > previous_seq {
                (false, seq)
            } else {
                (true, w["update_seq"].as_u64().unwrap_or(0))
            }
        });
        for w in fresh {
            let seq = w.get("capture_seq").and_then(Value::as_u64).unwrap_or(0);
            let upd = w.get("update_seq").and_then(Value::as_u64).unwrap_or(0);
            let is_new = seq > previous_seq;
            self.last_wild_seq = self.last_wild_seq.max(seq);
            self.last_wild_update_seq = self.last_wild_update_seq.max(upd);
            if in_battle_now {
                // Consume cursors but never let queued/late wild captures leak onto an active battle screen.
                continue;
            }
            self.tick(now, settings);
            let row = Self::normalize(w, tables, watch);
            if !is_new {
                // pet_changed: refresh the same card/list row, or let a newly-qualified row enter the list.
                let updated_at = w.get("updated_at").and_then(Value::as_f64).unwrap_or(now);
                self.refresh_wild(row, updated_at, now, settings);
                continue;
            }
            let at = w.get("captured_at").and_then(Value::as_f64).unwrap_or(now);
            self.battle_id = None;
            self.process_wild(row, at, now, settings);
        }
        self.tick(now, settings);
        let mut mode = "standard";
        let mut row = Value::Null;
        if let Some(h) = &self.hold {
            row = h.row.clone();
        } else if self.in_list {
            mode = if self.rows.is_empty() {
                "hidden"
            } else {
                "list"
            };
        } else if let Some(w) = &self.normal_wild {
            row = w.clone();
        } else if let Some(id) = &self.battle_id {
            if let Some(b) = core.battles.iter().find(|b| b["id"].as_str() == Some(id)) {
                row = Self::normalize(b, tables, watch);
            }
        }
        let rows: Vec<Value> = self.rows.iter().map(|e| e.row.clone()).collect();
        // Persistent battle-only strip: strictly the immediately previous battle's captured pet while
        // a new battle is active. Current-battle captures do not touch it; a prior battle with no
        // capture shows nothing (never falls back to older captures). Disabled setting means no strip.
        let battle_standard = core.active.is_some()
            && self.hold.is_none()
            && !self.in_list
            && self.normal_wild.is_none();
        let only_current_battle = self.battle_only_id.is_some();
        let extra =
            if battle_standard && settings.battle_previous_capture_row && !only_current_battle {
                previous_battle_capture_row(
                    core,
                    tables,
                    watch,
                    settings.battle_previous_capture_gap_secs,
                )
                .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
        let force_show = self.hold.is_some() || self.normal_wild.is_some() || !extra.is_null();
        json!({
            "ok": true, "version": core.version, "overlay_enabled": settings.overlay_enabled, "reduce_motion":settings.reduce_motion,
            "overlay_auto_hide_secs": settings.overlay_auto_hide_secs,
            "overlay_minimal_mode": settings.overlay_minimal_mode,
            "mode": mode, "row": row, "rows": rows, "extra": extra, "force_show": force_show,
            "watch": watch, "capture_settings": {
                "entry_secs": settings.capture_entry_secs, "row_secs": settings.capture_row_secs, "exit_secs": settings.capture_exit_secs,
            }
        })
    }
}

fn medals_count(row: &Value) -> usize {
    let names = row
        .get("medal_names")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    if names > 0 {
        names
    } else {
        row.get("medals")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0)
    }
}
fn bonus_count(row: &Value) -> usize {
    row.get("bonus")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0)
}
fn nature_hit(row: &Value) -> bool {
    row.get("watch_eval")
        .and_then(|e| e.get("nature"))
        .and_then(|n| n.get("matched"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}
fn full_hit(row: &Value) -> bool {
    let eval = &row["watch_eval"];
    eval["tracked"] == true && eval["full"] == true
}
fn eligible_list(row: &Value) -> bool {
    full_hit(row) || bonus_count(row) >= 1 || medals_count(row) >= 1 || nature_hit(row)
}
/// Lexicographic rarity: medals > nature hit > matched lock bonuses > total bonuses.
fn priority(row: &Value) -> (usize, u8, usize, usize) {
    let e = row.get("watch_eval").unwrap_or(&Value::Null);
    let hit = nature_hit(row);
    // Lock-bonus hits are only a tie-breaker after nature actually hit; otherwise they earn no priority.
    let matched_bonus = if hit {
        e.get("matched_bonus")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0)
    } else {
        0
    };
    (
        medals_count(row),
        u8::from(hit),
        matched_bonus,
        bonus_count(row),
    )
}

/// While `core.active` is the current battle, select only the immediately preceding battle record
/// (newest start time strictly before this battle, excluding the active id). Return its captured
/// pet row only when that exact previous battle has a non-empty `caught` payload.
fn previous_battle_capture_row(
    core: &State,
    tables: &Tables,
    watch: &WatchConfig,
    max_gap_secs: f64,
) -> Option<Value> {
    let active = core.active.as_ref()?;
    let prev = core
        .battles
        .iter()
        .filter(|b| b.get("id").and_then(Value::as_str) != Some(active.record_id.as_str()))
        .filter(|b| {
            b.get("started_at")
                .and_then(Value::as_f64)
                .map(|start| start <= active.start + 0.001)
                .unwrap_or(false)
        })
        .max_by(|a, b| {
            let ta = a.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
            let tb = b.get("started_at").and_then(Value::as_f64).unwrap_or(0.0);
            ta.total_cmp(&tb)
        })?;
    // The strip is for a quick continuation into the next battle. Evaluate the idle gap at this
    // battle's start (using the previous battle's end), so the strip stays stable for this battle.
    let prev_end = prev
        .get("ended_at")
        .and_then(Value::as_f64)
        .or_else(|| prev.get("started_at").and_then(Value::as_f64))
        .unwrap_or(0.0);
    if active.start - prev_end > max_gap_secs + 1e-6 {
        return None;
    }
    let has_capture = prev
        .get("caught")
        .and_then(Value::as_object)
        .map(|c| !c.is_empty())
        .unwrap_or(false);
    if !has_capture {
        return None;
    }
    Some(OverlayPresenter::normalize(prev, tables, watch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn at_rfc(t: f64) -> String {
        Utc.timestamp_millis_opt((t * 1000.0) as i64)
            .single()
            .unwrap()
            .to_rfc3339()
    }
    fn tables() -> Tables {
        Tables::default()
    }
    fn capture(t: f64, gid: i64, attack: i32, medals: &[i32], mutation: i32) -> Value {
        let items: Vec<Value> = medals
            .iter()
            .map(
                |_| json!({"id":1001,"name":"大块头","icon":"icons/medal/img_MedalIcon_Huge.webp"}),
            )
            .collect();
        // Distinct medal icons are not required for ranking: each explicit item is counted by medal_names/icons.
        let items: Vec<Value> = items
            .into_iter()
            .enumerate()
            .map(|(i, mut v)| {
                if i > 0 {
                    v["name"] = json!(format!("奖牌{}", i));
                    v["icon"] = json!(format!("icons/medal/m{}.webp", i));
                }
                v
            })
            .collect();
        json!({"kind":"pet_acquired","at":at_rfc(t),"event":{"pet":{"gid":gid,"species":"小翼龙","base_conf_id":3209,"level":12,"mutation":mutation,"blood":11,"voice":0,"height":50,"weight":25000,
            "attributes":{"attack":{"talent":if attack>0 {60} else {0}},"hp":{"talent":0}},"medal_items":items}}})
    }
    fn new_state() -> State {
        let mut s = State::new();
        s.capture_outside_enabled = true;
        s
    }
    #[test]
    fn wild_capture_roundtrips_through_detail_enrichment_pipeline() {
        let t = tables();
        let mut s = new_state();
        let t0 = 1_800_100_050.0;
        s.handle(&capture(t0, 77001, 1, &[], 0), t0);
        let raw = s.wild_captures[0].clone();
        let mut detail = crate::enrich_detail(raw, &t);
        let slim = slim_battle(&detail, &t);
        crate::merge_detail_derived(&mut detail, &slim, &t);
        assert_eq!(detail["id"], "wild-77001");
        assert_eq!(detail["battle_kind"], "outside");
        assert!(detail["units"][0]["raw"]["stat_list"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false));
        assert!(detail["caught"]["pet"].is_object());
    }

    #[test]
    fn unmatched_nature_bonus_hits_do_not_raise_priority() {
        let miss = json!({"bonus":["a","b","c"],"medal_names":[],"watch_eval":{"nature":{"matched":false},"matched_bonus":["a","b","c"]}});
        let hit = json!({"bonus":["a"],"medal_names":[],"watch_eval":{"nature":{"matched":true},"matched_bonus":["a"]}});
        assert!(
            priority(&hit) > priority(&miss),
            "nature hit outranks raw unmatched bonus hits"
        );
        let miss2 = json!({"bonus":["a"],"medal_names":[],"watch_eval":{"nature":{"matched":false},"matched_bonus":["a","b","c"]}});
        assert_eq!(
            priority(&miss2).2,
            0,
            "unmatched nature contributes zero matched-bonus priority"
        );
    }

    #[test]
    fn slow_then_two_fast_captures_form_bottom_anchored_list_and_expire() {
        let t = tables();
        let mut s = new_state();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_000.0;
        s.handle(&capture(t0, 1, 0, &[], 0), t0);
        let v = p.compose(&s, &t, &watch, &cfg, t0);
        assert_eq!(v["mode"], "standard");
        assert_eq!(v["row"]["id"], "wild-1");
        // Second capture within 3s: first standard capture is retroactively promoted into the list.
        s.handle(&capture(t0 + 2.9, 2, 1, &[], 0), t0 + 2.9);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 2.9);
        assert_eq!(v["mode"], "list");
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["id"], "wild-1");
        assert_eq!(rows[1]["id"], "wild-2");
        // An ineligible 0-bonus capture without medals/nature hit does not enter the list.
        s.handle(&capture(t0 + 4.0, 3, 0, &[], 0), t0 + 4.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 4.0);
        assert_eq!(v["rows"].as_array().unwrap().len(), 2);
        // Rows live for the default 8s from entering the list; both promoted rows expire together at ~t0+10.9.
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 10.0);
        assert_eq!(v["rows"].as_array().unwrap().len(), 2);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 10.95);
        assert_eq!(v["mode"], "hidden");
        assert_eq!(v["rows"].as_array().unwrap().len(), 0);
        // Default 8s without any wild capture exits list mode.
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 12.01);
        assert_ne!(v["mode"], "list");
        assert_eq!(v["rows"].as_array().unwrap().len(), 0);
    }
    #[test]
    fn protected_rows_survive_more_medals_and_a_seventh_full_hit() {
        let mut p = OverlayPresenter::default();
        let protected = |id| json!({"id":id,"watch_eval":{"tracked":true,"full":true}});
        let ordinary = |id| json!({"id":id,"medal_names":["a","b","c"]});
        for id in 0..6 {
            p.add_entry(ordinary(id), 100., 8., false);
        }
        p.add_entry(protected(6), 101., 8., false);
        p.add_entry(ordinary(7), 102., 8., false);
        assert_eq!(p.rows[0].row["id"], 2);
        assert_eq!(p.rows[4].row["id"], 6);
        for id in 8..13 {
            p.add_entry(protected(id), 103., 8., false);
        }
        p.add_entry(protected(13), 104., 8., false);
        p.add_entry(ordinary(14), 105., 8., false);
        assert_eq!(p.rows.len(), LIST_CAP);
        assert_eq!(p.rows[0].row["id"], 6);
        assert_eq!(p.rows[5].row["id"], 12);
        p.add_entry(protected(15), 117., 8., false);
        assert_eq!(p.rows[0].row["id"], 8);
        assert_eq!(p.rows[5].row["id"], 15);
    }

    #[test]
    fn disabling_watch_releases_idle_tail_early() {
        let cfg = RuntimeSettings {
            capture_row_secs: 6.,
            capture_exit_secs: 2.,
            ..RuntimeSettings::default()
        };
        let mut p = OverlayPresenter::default();
        for at in [100., 101.] {
            p.process_wild(
                json!({"id":at,"watch_eval":{"tracked":true,"full":true}}),
                at,
                at,
                &cfg,
            );
        }
        p.tick(103., &cfg);
        assert_eq!(p.next_change(&cfg), 113.);
        p.refresh_watch(&WatchConfig::default());
        p.tick(104., &cfg);
        assert!(p.rows.is_empty());
        assert!(!p.in_list);
        assert!(p.next_change(&cfg).is_infinite());
    }

    #[test]
    fn protection_tracks_edits_and_refreshes_without_renewing_lifetime() {
        let mut p = OverlayPresenter::default();
        let cfg = RuntimeSettings::default();
        let watch =
            WatchConfig::from_value(json!({"enabled":true,"groups":[{"species":"小翼龙"}]}))
                .unwrap()
                .cleaned();
        let mut row = json!({"species":"小翼龙","id":"wild-1","captured_at":100.,"bonus":["生命"]});
        p.process_wild(row.clone(), 100., 100., &cfg);
        p.process_wild(
            json!({"species":"翼龙","id":"wild-2","bonus":["物攻"]}),
            101.,
            101.,
            &cfg,
        );
        p.refresh_watch(&watch);
        assert_eq!(p.rows[0].expires(), 117.);
        assert_eq!(p.rows[1].expires(), 109.);
        p.refresh_watch(&WatchConfig::default());
        assert_eq!(p.rows[0].expires(), 109.);
        row["watch_eval"] = json!({"tracked":true,"full":true});
        p.refresh_wild(row.clone(), 105., 105., &cfg);
        p.tick(109., &cfg);
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.next_change(&cfg), 117.);
        p.refresh_wild(row.clone(), 110., 110., &cfg);
        p.process_wild(json!({"id":"wild-3","bonus":["物攻"]}), 111., 111., &cfg);
        assert_eq!(p.rows.len(), 2);
        assert_eq!(p.next_change(&cfg), 117.);
        p.tick(117., &cfg);
        p.refresh_wild(row, 117., 117., &cfg);
        assert_eq!(p.rows.len(), 1);
        assert_eq!(p.rows[0].row["id"], "wild-3");
    }

    #[test]
    fn higher_rarity_evicts_weakest_anywhere_and_newest_stays_at_bottom() {
        let t = tables();
        let mut s = new_state();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_100.0;
        // First is promoted (0 bonus); second starts list mode; fill to capacity with one-bonus pets.
        s.handle(&capture(t0, 10, 0, &[], 0), t0);
        for i in 1..=5 {
            let at = t0 + i as f64 * 0.5;
            s.handle(&capture(at, 10 + i, 1, &[], 0), at);
        }
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 3.0);
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 6, "compact list now holds six rows");
        assert!(
            rows.iter().any(|r| r["id"] == "wild-10"),
            "weak 0-bonus first row should still be present before stronger arrival"
        );
        // A medal-bearing pet outranks all one-bonus rows and squeezes out the weakest (wild-10).
        s.handle(&capture(t0 + 3.1, 99, 0, &[1], 0), t0 + 3.1);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 3.1);
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!(
            rows.last().unwrap()["id"],
            "wild-99",
            "newest always enters at the bottom"
        );
        assert!(
            rows.iter().all(|r| r["id"] != "wild-10"),
            "weakest row is evicted from its old position"
        );
        // Double-medal pet ranks above one-medal; newest remains bottom.
        s.handle(&capture(t0 + 3.2, 100, 0, &[1, 2], 0), t0 + 3.2);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 3.2);
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.last().unwrap()["id"], "wild-100");
        assert!(rows.iter().any(|r| r["id"] == "wild-99"));
    }
    #[test]
    fn mutation_takes_over_full_card_and_captures_during_dwell_are_discarded_from_overlay_only() {
        let t = tables();
        let mut s = new_state();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_200.0;
        s.handle(&capture(t0, 20, 1, &[], 8), t0); // colorful mutation
        let v = p.compose(&s, &t, &watch, &cfg, t0);
        assert_eq!(v["mode"], "standard");
        assert_eq!(v["row"]["id"], "wild-20");
        assert!(v["row"]["mutation_tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["key"] == "colorful"));
        // During the 20s dwell, more captures are still stored in core but never appear on overlay.
        s.handle(&capture(t0 + 1.0, 21, 1, &[], 0), t0 + 1.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 1.0);
        assert_eq!(v["row"]["id"], "wild-20");
        assert!(v["rows"].as_array().unwrap().is_empty());
        assert_eq!(
            s.wild_captures.len(),
            2,
            "dashboard history still receives the suppressed capture"
        );
        // After the dwell timer expires the finished mutation card stays as a stable hidden fallback;
        // it must not fall back to an older battle row with a different popup_seq.
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 20.5);
        assert_eq!(v["row"]["id"], "wild-20");
        assert_eq!(v["row"]["popup_seq"], 1);
        assert!(v["rows"].as_array().unwrap().is_empty());
        // After normal dwell expires, next capture begins as a fresh normal capture.
        s.handle(&capture(t0 + 21.0, 22, 1, &[], 0), t0 + 21.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 21.0);
        assert_eq!(v["mode"], "standard");
        assert_eq!(v["row"]["id"], "wild-22");
    }
    #[test]
    fn delayed_poll_does_not_leak_captures_from_inside_mutation_dwell() {
        let t = tables();
        let mut s = new_state();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_250.0;
        s.handle(&capture(t0, 30, 1, &[], 8), t0); // colorful at t0, dwell until t0+20
        s.handle(&capture(t0 + 10.0, 31, 1, &[], 0), t0 + 10.0); // arrives during dwell
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 21.0); // first poll is delayed until after dwell
        assert_eq!(
            s.wild_captures.len(),
            2,
            "dashboard still stores the suppressed capture"
        );
        let shown_id = v["row"].get("id").and_then(Value::as_str).unwrap_or("");
        assert_ne!(
            shown_id, "wild-31",
            "capture at t10 must not leak just because poll was delayed"
        );
        assert!(v["rows"].as_array().unwrap().is_empty());
    }
    #[test]
    fn pet_changed_gaining_a_bonus_enters_active_list_and_keeps_popup_metadata() {
        let t = tables();
        let mut s = new_state();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_270.0;
        s.handle(&capture(t0, 40, 1, &[], 0), t0);
        s.handle(&capture(t0 + 1.0, 41, 0, &[], 0), t0 + 1.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 1.0);
        assert_eq!(
            v["rows"].as_array().unwrap().len(),
            1,
            "gid41 is ineligible with zero bonuses"
        );
        let changed = json!({"kind":"pet_changed","at":at_rfc(t0 + 2.0),"event":{"pet":{"gid":41,"species":"小翼龙","base_conf_id":3209,"level":12,"mutation":0,"blood":11,"voice":0,"height":50,"weight":25000,"attributes":{"attack":{"talent":60}},"medal_items":[]}}});
        s.handle(&changed, t0 + 2.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 2.0);
        let rows = v["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.last().unwrap()["id"],
            "wild-41",
            "newly-qualified refreshed pet enters at bottom"
        );
        assert!(rows.last().unwrap().get("popup_seq").is_some());
    }

    #[test]
    fn previous_battle_capture_strip_is_strict_persistent_and_replaced_only_on_next_battle() {
        let t = tables();
        let mut s = State::new();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_290.0;
        let enter = |id: &str, at: f64| json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":id,"stage":"enter","atMs":(at*1000.0) as i64,"pet":{"species":"小翼龙","baseConfId":3209,"level":12,"gender":1,"height":50,"weight":25000,"voice":0,"hp":288}}});
        let end = |id: &str, at: f64| json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":id,"stage":"end","atMs":(at*1000.0) as i64}});
        let cap = |gid: i64, at: f64| json!({"kind":"pet_acquired","at":at_rfc(at),"event":{"pet":{"gid":gid,"species":"小翼龙","base_conf_id":3209,"level":12,"mutation":0,"blood":11,"attributes":{"attack":{"talent":48}}}}});
        // Battle A: no earlier battle exists. Capturing A does NOT create/update the strip in A itself.
        s.handle(&enter("chain-a", t0), t0);
        let v = p.compose(&s, &t, &watch, &cfg, t0);
        assert!(v["extra"].is_null(), "no previous battle yet");
        s.handle(&cap(99011, t0 + 1.0), t0 + 1.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 1.0);
        assert_eq!(v["row"]["id"], "v3-pve-chain-a");
        assert!(
            v["extra"].is_null(),
            "current-battle capture never fills the previous-battle strip"
        );
        s.handle(&end("chain-a", t0 + 1.2), t0 + 1.2);
        assert!(
            p.compose(&s, &t, &watch, &cfg, t0 + 1.3)["extra"].is_null(),
            "no strip outside battle"
        );
        // Enter B: strip refreshes to A's captured pet and persists for the whole battle (no 5s expiry).
        s.handle(&enter("chain-b", t0 + 1.4), t0 + 1.4);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 1.5);
        assert_eq!(v["row"]["id"], "v3-pve-chain-b");
        assert_eq!(v["extra"]["id"], "v3-pve-chain-a");
        assert_eq!(v["extra"]["species"], "小翼龙");
        assert!(v["rows"].as_array().unwrap().is_empty());
        assert!(v["force_show"].as_bool().unwrap());
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 30.0);
        assert!(
            v["extra"].is_object(),
            "strip lasts throughout the active battle, not five seconds"
        );
        assert_eq!(v["extra"]["id"], "v3-pve-chain-a");
        // Capturing inside B still leaves the strip on A until the next battle starts.
        s.handle(&cap(99012, t0 + 31.0), t0 + 31.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 31.0);
        assert_eq!(v["row"]["id"], "v3-pve-chain-b");
        assert_eq!(
            v["extra"]["id"], "v3-pve-chain-a",
            "capture inside current battle does not rewrite the strip immediately"
        );
        // Setting off hides it without changing history.
        let mut off = cfg.clone();
        off.battle_previous_capture_row = false;
        let v = p.compose(&s, &t, &watch, &off, t0 + 31.1);
        assert!(v["extra"].is_null());
        assert_eq!(v["row"]["id"], "v3-pve-chain-b");
        // Enter C: strip is replaced by the immediately previous battle B's captured pet.
        s.handle(&end("chain-b", t0 + 32.0), t0 + 32.0);
        s.handle(&enter("chain-c", t0 + 32.1), t0 + 32.1);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 32.2);
        assert_eq!(v["row"]["id"], "v3-pve-chain-c");
        assert_eq!(
            v["extra"]["id"], "v3-pve-chain-b",
            "new battle replaces the strip with just-finished battle capture"
        );
        // C exits without a capture. D must show nothing — never fall back to B or A.
        s.handle(&end("chain-c", t0 + 33.0), t0 + 33.0);
        s.handle(&enter("chain-d", t0 + 33.1), t0 + 33.1);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 33.2);
        assert_eq!(v["row"]["id"], "v3-pve-chain-d");
        assert!(
            v["extra"].is_null(),
            "previous battle C had no capture: no strip, no fallback to older captures"
        );
    }

    #[test]
    fn battle_interrupting_compact_list_discards_all_wild_rows_and_shows_only_current_battle() {
        let t = tables();
        let mut s = new_state();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_360.0;
        let enter = |id: &str, at: f64| json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":id,"stage":"enter","atMs":(at*1000.0) as i64,"pet":{"species":"小翼龙","baseConfId":3209,"level":12,"gender":1,"height":50,"weight":25000,"voice":0,"hp":288}}});
        let end = |id: &str, at: f64| json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":id,"stage":"end","atMs":(at*1000.0) as i64}});
        // Older battle P captured a pet, so without suppression a subsequent battle would show P in `extra`.
        // End it well over the 5s post-battle grace before testing wild catches outside battle.
        s.handle(&enter("older", t0 - 20.0), t0 - 20.0);
        let _ = p.compose(&s, &t, &watch, &cfg, t0 - 20.0);
        s.handle(&capture(t0 - 19.0, 80001, 1, &[], 0), t0 - 19.0);
        let _ = p.compose(&s, &t, &watch, &cfg, t0 - 19.0);
        s.handle(&end("older", t0 - 18.0), t0 - 18.0);
        let _ = p.compose(&s, &t, &watch, &cfg, t0 - 17.9);
        // Rapid out-of-battle catches fill the compact list.
        s.handle(&capture(t0 + 3.0, 91001, 1, &[], 0), t0 + 3.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 3.0);
        assert_eq!(v["mode"], "standard");
        s.handle(&capture(t0 + 3.4, 91002, 1, &[], 0), t0 + 3.4);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 3.4);
        assert_eq!(v["mode"], "list");
        assert_eq!(v["rows"].as_array().unwrap().len(), 2);
        // A third wild capture is already in core but not yet polled when the battle starts.
        s.handle(&capture(t0 + 4.0, 91003, 1, &[], 0), t0 + 4.0);
        s.handle(&enter("interrupt", t0 + 4.2), t0 + 4.2);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 4.2);
        assert_eq!(
            v["mode"], "standard",
            "list exits on the very first battle poll"
        );
        assert!(
            v["rows"].as_array().unwrap().is_empty(),
            "all displayed wild rows are discarded"
        );
        assert_eq!(
            v["row"]["id"], "v3-pve-interrupt",
            "only current battle card is the standard row"
        );
        assert_eq!(v["row"]["in_battle"], true);
        assert!(
            v["extra"].is_null(),
            "this interrupted battle shows no previous-capture strip either"
        );
        assert_eq!(
            s.wild_captures.len(),
            3,
            "dashboard history still keeps all three real wild captures"
        );
        // Still the same battle on later polls: suppressed/queued wild events must not leak back.
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 4.6);
        assert_eq!(v["mode"], "standard");
        assert!(v["rows"].as_array().unwrap().is_empty());
        assert!(v["extra"].is_null());
        assert_eq!(v["row"]["id"], "v3-pve-interrupt");
        // Capturing inside this battle updates only its current card; no strip appears mid-battle.
        s.handle(&capture(t0 + 5.0, 92001, 1, &[], 0), t0 + 5.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 5.0);
        assert_eq!(v["row"]["id"], "v3-pve-interrupt");
        assert_eq!(v["row"]["pet_state"], "caught");
        assert!(v["extra"].is_null());
        assert!(v["rows"].as_array().unwrap().is_empty());
        // Next battle returns to normal previous-battle behavior and shows the just-finished interrupt capture.
        s.handle(&end("interrupt", t0 + 6.0), t0 + 6.0);
        s.handle(&enter("after", t0 + 6.1), t0 + 6.1);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 6.2);
        assert_eq!(v["row"]["id"], "v3-pve-after");
        assert_eq!(v["extra"]["id"], "v3-pve-interrupt");
        assert!(v["rows"].as_array().unwrap().is_empty());
    }

    #[test]
    fn previous_capture_strip_hides_when_gap_exceeds_configurable_threshold() {
        let t = tables();
        let watch = WatchConfig::default();
        let cfg = RuntimeSettings::default();
        let t0 = 1_800_100_390.0;
        let enter = |id: &str, at: f64| json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":id,"stage":"enter","atMs":(at*1000.0) as i64,"pet":{"species":"小翼龙","baseConfId":3209,"level":12,"gender":1,"height":50,"weight":25000,"voice":0,"hp":288}}});
        let end = |id: &str, at: f64| json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":id,"stage":"end","atMs":(at*1000.0) as i64}});
        let prep = |battle_start: f64| {
            let mut s = new_state();
            let mut p = OverlayPresenter::for_state(&s);
            s.handle(&enter("a", battle_start), battle_start);
            let _ = p.compose(&s, &t, &watch, &cfg, battle_start);
            s.handle(
                &capture(battle_start + 1.0, 80001, 1, &[], 0),
                battle_start + 1.0,
            );
            let _ = p.compose(&s, &t, &watch, &cfg, battle_start + 1.0);
            s.handle(&end("a", battle_start + 5.0), battle_start + 5.0);
            let _ = p.compose(&s, &t, &watch, &cfg, battle_start + 5.0);
            (s, p)
        };
        let (mut s, mut p) = prep(t0);
        // Next battle starts exactly 10.0s after previous ended: default threshold includes it.
        s.handle(&enter("b", t0 + 15.0), t0 + 15.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 15.1);
        assert_eq!(v["extra"]["id"], "v3-pve-a");
        let mut tight = cfg.clone();
        tight.battle_previous_capture_gap_secs = 9.9;
        assert!(
            p.compose(&s, &t, &watch, &tight, t0 + 15.2)["extra"].is_null(),
            "configured gap 9.9 < actual 10 hides it"
        );
        let mut wide = cfg.clone();
        wide.battle_previous_capture_gap_secs = 12.0;
        assert_eq!(
            p.compose(&s, &t, &watch, &wide, t0 + 15.3)["extra"]["id"],
            "v3-pve-a"
        );
        // 10.1 seconds after previous end: default(10.0) hides immediately.
        let (mut late_s, mut late_p) = prep(t0 + 100.0);
        late_s.handle(&enter("late", t0 + 115.1), t0 + 115.1);
        let v = late_p.compose(&late_s, &t, &watch, &cfg, t0 + 115.2);
        assert!(
            v["extra"].is_null(),
            "gap 10.1 > default 10.0: no previous-capture strip"
        );
        assert_eq!(v["row"]["id"], "v3-pve-late");
    }

    #[test]
    fn previous_capture_strip_can_be_disabled_without_losing_captured_row() {
        let t = tables();
        let mut s = State::new();
        let mut p = OverlayPresenter::for_state(&s);
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let t0 = 1_800_100_300.0;
        let enter = |id: &str, at: f64| json!({"kind":"pve_battle","at":at_rfc(at),"event":{"id":id,"stage":"enter","atMs":(at*1000.0) as i64,"pet":{"species":"小翼龙","baseConfId":3209,"level":12,"gender":1,"height":50,"weight":25000,"voice":0,"hp":288}}});
        s.handle(&enter("extra", t0), t0);
        let _ = p.compose(&s, &t, &watch, &cfg, t0);
        let cap = json!({"kind":"pet_acquired","at":at_rfc(t0 + 2.0),"event":{"pet":{"gid":99002,"species":"小翼龙","base_conf_id":3209,"level":12,"mutation":0,"blood":11,"attributes":{"attack":{"talent":48}}}}});
        s.handle(&cap, t0 + 2.0);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 2.0);
        assert_eq!(v["mode"], "standard");
        assert_eq!(v["row"]["id"], "v3-pve-extra");
        assert!(v["extra"].is_null());
        let end = json!({"kind":"pve_battle","at":at_rfc(t0 + 2.2),"event":{"id":"extra","stage":"end","atMs":((t0 + 2.2)*1000.0) as i64}});
        s.handle(&end, t0 + 2.2);
        s.handle(&enter("extra-next", t0 + 2.3), t0 + 2.3);
        let v = p.compose(&s, &t, &watch, &cfg, t0 + 2.4);
        assert_eq!(
            v["extra"]["id"], "v3-pve-extra",
            "default on: previous capture is shown"
        );
        let mut off = cfg.clone();
        off.battle_previous_capture_row = false;
        let v = p.compose(&s, &t, &watch, &off, t0 + 2.5);
        assert!(
            v["extra"].is_null(),
            "setting off hides supplementary strip"
        );
        assert_eq!(v["row"]["id"], "v3-pve-extra-next");
        assert_eq!(
            s.battles
                .iter()
                .filter(|b| b.get("caught").map(|c| c.is_object()).unwrap_or(false))
                .count(),
            1,
            "disable only affects display; captured history remains"
        );
    }

    #[test]
    fn capture_order_survives_pet_changed_before_first_poll() {
        let mut core = new_state();
        let mut presenter = OverlayPresenter::for_state(&core);
        core.handle(&capture(1000., 1, 1, &[], 0), 1000.);
        core.handle(&capture(1001., 2, 1, &[], 0), 1001.);
        core.handle(
            &json!({"kind":"pet_changed","event":{"pet":{"gid":1,"nature":6}}}),
            1002.,
        );
        let view = presenter.compose(
            &core,
            &tables(),
            &WatchConfig::default(),
            &RuntimeSettings::default(),
            1002.,
        );
        assert_eq!(view["mode"], "list");
        assert_eq!(view["rows"][0]["id"], "wild-1");
        assert_eq!(view["rows"][1]["id"], "wild-2");
    }

    #[test]
    fn active_card_outranks_old_refresh_and_list_timeout_does_not_replay_history() {
        let tables = tables();
        let mut s = new_state();
        let cfg = RuntimeSettings::default();
        let watch = WatchConfig::default();
        let enter = |id: &str| {
            json!({"kind":"pve_battle","event":{"id":id,"stage":"enter",
            "pet":{"species":"小翼龙","baseConfId":3209,"height":50,"weight":25000,"voice":0}}})
        };
        let end = |id: &str| json!({"kind":"pve_battle","event":{"id":id,"stage":"end"}});
        s.handle(&enter("a"), 1100.);
        s.handle(&capture(1101., 20, 1, &[], 0), 1101.);
        s.handle(&end("a"), 1102.);
        let mut p = OverlayPresenter::for_state(&s);
        assert!(
            p.compose(&s, &tables, &watch, &cfg, 1102.)["row"].is_null(),
            "a restored historical catch must not produce a popup"
        );
        s.handle(&enter("b"), 1103.);
        s.handle(
            &json!({"kind":"pet_changed","event":{"pet":{"gid":20,"nature":6}}}),
            1103.5,
        );
        s.battles.swap(0, 1); // even a legacy snapshot may be in refresh order
        let state = p.compose(&s, &tables, &watch, &cfg, 1103.5);
        assert_eq!(state["row"]["id"], "v3-pve-b");
        assert_eq!(state["extra"]["id"], "v3-pve-a");
        s.battles.swap(0, 1);
        s.handle(&capture(1104., 21, 1, &[], 0), 1104.);
        s.handle(&end("b"), 1105.);
        assert_eq!(
            p.compose(&s, &tables, &watch, &cfg, 1105.)["row"]["id"],
            "v3-pve-b"
        );
        s.handle(&capture(1111., 22, 1, &[], 0), 1111.);
        s.handle(&capture(1112., 23, 1, &[], 0), 1112.);
        assert_eq!(p.compose(&s, &tables, &watch, &cfg, 1112.)["mode"], "list");
        assert!(p.compose(&s, &tables, &watch, &cfg, 1121.)["row"].is_null());
    }
}
