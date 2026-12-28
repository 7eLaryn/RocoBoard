//! Bounded history: 7-day TTL, whole-database byte/record caps and value-aware victim selection.
use super::{evaluate_watch, slim_battle, Tables};
use crate::policy::RuntimeSettings;
use crate::watch::WatchConfig;
use battle_core::State;
use serde_json::Value;
use std::collections::HashSet;
use store::Store;

#[derive(Clone)]
struct Victim {
    id: String,
    wild: bool,
    /// 0 unprotected wild, 1 unprotected battle, 2 protected (high rarity); lower is pruned first.
    tier: u8,
    /// Ascending value: medals, nature hit, matched lock bonuses, total bonuses.
    value: (usize, u8, usize, usize),
    time: f64,
}
fn id_of(v: &Value) -> String {
    v.get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}
fn medal_count(row: &Value) -> usize {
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
fn live_active_id(core: &State, now: f64) -> String {
    core.active
        .as_ref()
        .filter(|a| now - a.start <= battle_core::ACTIVE_STALE_SEC)
        .map(|a| a.record_id.clone())
        .unwrap_or_default()
}
fn is_protected(row: &Value) -> bool {
    let tags = row.get("mutation_tags").and_then(Value::as_array);
    let rare_mutation = tags
        .map(|a| {
            a.iter().any(|t| {
                matches!(
                    t.get("key").and_then(Value::as_str),
                    Some("shiny" | "colorful" | "shiny_colorful")
                )
            })
        })
        .unwrap_or(false);
    let medals = medal_count(row);
    let full = row
        .get("watch_eval")
        .and_then(|e| e.get("full"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    rare_mutation || medals >= 2 || full
}
fn value_of(row: &Value) -> (usize, u8, usize, usize) {
    let medals = medal_count(row);
    let bonuses = row
        .get("bonus")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    let eval = row.get("watch_eval").unwrap_or(&Value::Null);
    let nature = eval
        .get("nature")
        .and_then(|n| n.get("matched"))
        .and_then(Value::as_bool)
        .unwrap_or(false) as u8;
    let matched_bonus = if nature == 1 {
        eval.get("matched_bonus")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0)
    } else {
        0
    };
    (medals, nature, matched_bonus, bonuses)
}
fn slim_of(b: &Value, tables: &Tables, watch: &WatchConfig) -> Value {
    let mut row = slim_battle(b, tables);
    row["watch_eval"] = evaluate_watch(watch, &row);
    row
}
fn victims(core: &State, tables: &Tables, watch: &WatchConfig, now: f64) -> Vec<Victim> {
    let active_id = live_active_id(core, now);
    let mut out = Vec::new();
    for w in &core.wild_captures {
        let row = slim_of(w, tables, watch);
        let protected = is_protected(&row);
        out.push(Victim {
            id: id_of(w),
            wild: true,
            tier: if protected { 2 } else { 0 },
            value: value_of(&row),
            time: w.get("captured_at").and_then(Value::as_f64).unwrap_or(0.0),
        });
    }
    for b in &core.battles {
        let id = id_of(b);
        if id == active_id {
            continue;
        }
        let row = slim_of(b, tables, watch);
        let protected = is_protected(&row);
        out.push(Victim {
            id,
            wild: false,
            tier: if protected { 2 } else { 1 },
            value: value_of(&row),
            time: b.get("started_at").and_then(Value::as_f64).unwrap_or(0.0),
        });
    }
    // Unprotected: low value first, oldest tie-break. Protected: always oldest first as a last resort.
    let key = |v: &Victim| {
        let value = if v.tier == 2 { (0, 0, 0, 0) } else { v.value };
        (v.tier, value, ordered(v.time))
    };
    out.sort_by(|a, b| key(a).cmp(&key(b)).then_with(|| a.id.cmp(&b.id)));
    out
}
fn ordered(t: f64) -> i64 {
    (t * 1000.0) as i64
}
fn remove_batch(core: &mut State, victims: &[Victim]) -> usize {
    let mut wild = HashSet::new();
    let mut battles = HashSet::new();
    for v in victims {
        let set = if v.wild { &mut wild } else { &mut battles };
        set.insert(v.id.as_str());
    }
    let before = core.wild_captures.len() + core.battles.len();
    for (rows, ids) in [
        (&mut core.wild_captures, wild),
        (&mut core.battles, battles),
    ] {
        if !ids.is_empty() {
            rows.retain(|row| !ids.contains(row.get("id").and_then(Value::as_str).unwrap_or("")));
        }
    }
    before - core.wild_captures.len() - core.battles.len()
}
fn prune_expired(core: &mut State, days: f64, now: f64) -> usize {
    let cutoff = now - days * 86400.0;
    let active_id = live_active_id(core, now);
    let wb = core.wild_captures.len();
    core.wild_captures
        .retain(|w| w.get("captured_at").and_then(Value::as_f64).unwrap_or(0.0) >= cutoff);
    let bb = core.battles.len();
    core.battles.retain(|b| {
        b.get("id").and_then(Value::as_str) == Some(active_id.as_str())
            || b.get("started_at").and_then(Value::as_f64).unwrap_or(0.0) >= cutoff
    });
    (wb - core.wild_captures.len()) + (bb - core.battles.len())
}

/// Enforce all retention limits. Returns number of removed records/events.
pub fn enforce(
    core: &mut State,
    tables: &Tables,
    watch: &WatchConfig,
    settings: &RuntimeSettings,
    store: &Store,
    db_path: &str,
    now: f64,
) -> Result<usize, String> {
    let cutoff = now - settings.history_retention_days * 86400.0;
    let mut removed = prune_expired(core, settings.history_retention_days, now);
    let max_records = settings.history_max_records as usize;
    let count = core.wild_captures.len() + core.battles.len();
    if count > max_records {
        let vs = victims(core, tables, watch, now);
        removed += remove_batch(core, &vs[..(count - max_records).min(vs.len())]);
    }
    let max_bytes = settings.history_max_bytes;
    if removed > 0 {
        core.version += 1;
        store.save_state(core, now)?;
        store.compact()?;
    }
    // The raw event journal is lower-value than visible captures: expired / oldest events go first.
    removed += store.prune_events_before(cutoff)?;
    if Store::file_bytes(db_path) > max_bytes {
        store.compact()?;
    }
    while Store::file_bytes(db_path) > max_bytes && store.event_count() > 0 {
        let n = store.event_count();
        let keep = (n / 2).min(n - 1);
        removed += store.prune_oldest_events(keep)?;
        store.compact()?;
    }
    // Whole database size cap: drop lowest-value visible records in chunks, compact, re-measure.
    for _ in 0..10_000 {
        if Store::file_bytes(db_path) <= max_bytes {
            break;
        }
        let vs = victims(core, tables, watch, now);
        if vs.is_empty() {
            break;
        }
        let chunk = (vs.len() / 8).clamp(1, 512).min(vs.len());
        let n = remove_batch(core, &vs[..chunk]);
        if n == 0 {
            break;
        }
        removed += n;
        core.version += 1;
        store.save_state(core, now)?;
        store.compact()?;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use serde_json::json;

    fn at_rfc(t: f64) -> String {
        Utc.timestamp_millis_opt((t * 1000.0) as i64)
            .single()
            .unwrap()
            .to_rfc3339()
    }
    fn cap_event(t: f64, gid: i64, attack: i64, medals: usize, mutation: i64) -> Value {
        let items: Vec<Value> = (0..medals).map(|i| json!({"id":1001+i as i64,"name":format!("奖牌{}",i),"icon":format!("icons/medal/m{}.webp",i)})).collect();
        json!({"kind":"pet_acquired","at":at_rfc(t),"event":{"pet":{"gid":gid,"species":"小翼龙","base_conf_id":3209,"level":12,"mutation":mutation,"blood":8,"voice":0,"height":50,"weight":25000,
            "attributes":{"attack":{"talent":if attack>0 {60} else {0}}},"medal_items":items}}})
    }
    #[test]
    fn retention_keeps_protected_captures_over_weak_ones_then_ttl_removes_all() {
        let tables = Tables::default();
        let mut s = State::new();
        s.capture_outside_enabled = true;
        let watch = WatchConfig::default();
        let t0 = 1_800_200_000.0;
        s.handle(&cap_event(t0, 1, 0, 0, 0), t0); // weak, oldest
        s.handle(&cap_event(t0 + 1.0, 2, 1, 0, 0), t0 + 1.0); // weak-ish with one bonus
        s.handle(&cap_event(t0 + 2.0, 3, 0, 2, 0), t0 + 2.0); // protected: >=2 distinct medals
        s.handle(&cap_event(t0 + 3.0, 4, 0, 0, 8), t0 + 3.0); // protected: colorful mutation
        assert_eq!(s.wild_captures.len(), 4);
        let path =
            std::env::temp_dir().join(format!("dsh-retention-test-{}.sqlite3", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let path_s = path.to_str().unwrap().to_string();
        let store = Store::open(&path_s).unwrap();
        let mut st = RuntimeSettings {
            history_max_records: 2,
            history_max_bytes: 1024 * 1024 * 1024,
            ..RuntimeSettings::default()
        };
        let removed = enforce(&mut s, &tables, &watch, &st, &store, &path_s, t0 + 10.0).unwrap();
        assert!(removed >= 2);
        assert_eq!(s.wild_captures.len(), 2);
        assert!(
            s.wild_captures.iter().any(|w| w["gid"] == 3),
            "two-medal pet protected"
        );
        assert!(
            s.wild_captures.iter().any(|w| w["gid"] == 4),
            "colorful pet protected"
        );
        assert!(
            s.wild_captures
                .iter()
                .all(|w| w["gid"] != 1 && w["gid"] != 2),
            "low value unprotected removed first"
        );
        // All records, including protected, expire after 7 days from capture.
        st.history_max_records = 2000;
        let removed = enforce(
            &mut s,
            &tables,
            &watch,
            &st,
            &store,
            &path_s,
            t0 + 7.0 * 86400.0 + 5.0,
        )
        .unwrap();
        assert!(removed >= 2);
        assert!(s.wild_captures.is_empty());
        drop(store);
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn protection_and_victim_order() {
        let shiny = json!({"medals":[],"bonus":[],"mutation_tags":[{"key":"shiny"}],"watch_eval":{"full":false}});
        let two_medals = json!({"medals":["a","b"],"bonus":[],"mutation_tags":[]});
        let full = json!({"medals":[],"bonus":[],"mutation_tags":[],"watch_eval":{"full":true}});
        let ordinary = json!({"medals":[],"bonus":[{"name":"x"}],"mutation_tags":[],"watch_eval":{"full":false}});
        assert!(is_protected(&shiny));
        assert!(is_protected(&two_medals));
        assert!(is_protected(&full));
        assert!(!is_protected(&ordinary));
        let a = json!({"medals":["a"],"bonus":[],"watch_eval":{"nature":{"matched":false}}});
        let b = json!({"medals":[],"bonus":[],"watch_eval":{"nature":{"matched":true}}});
        assert!(value_of(&a) > value_of(&b), "medal outranks nature hit");
    }
}
