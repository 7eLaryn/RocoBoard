//! The HTTP dispatch loop owns the response caches. Event ingestion can update
//! App while we serialize a snapshot or write its bytes to a slow client.
use super::{evaluate_watch, slim_battle, upstream_ok, App, Tables};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct PollCache {
    meta: Reply<(u64, bool, bool)>,
    overlay: Reply<u64>,
    battles: History,
    wild: History,
}

#[derive(Default)]
struct History {
    generation: u64,
    reply: Reply<u64>,
    rows: HashMap<Key, (u64, Value)>,
}

#[derive(Clone, Hash, PartialEq, Eq)]
enum Key {
    Record(String),
    // Legacy imports can have absent or duplicate IDs. Never reuse such a
    // row by index across updates, or one pet could be displayed twice.
    Uncached(usize),
}

#[derive(Serialize)]
struct HistoryReply<'a> {
    #[serde(flatten)]
    header: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    battles: Option<Vec<&'a Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    wild: Option<Vec<&'a Value>>,
}

#[derive(Default)]
struct Reply<K> {
    key: Option<K>,
    valid_until: f64,
    bytes: Vec<u8>,
    hits: u64,
    misses: u64,
}

impl<K: PartialEq> Reply<K> {
    fn hit(&mut self, key: &K, now: f64) -> bool {
        if self.key.as_ref() == Some(key) && now < self.valid_until {
            self.hits += 1;
            true
        } else {
            self.misses += 1;
            false
        }
    }
    fn update(&mut self, key: K, deadline: f64, payload: impl Serialize) -> &[u8] {
        self.key = Some(key);
        self.valid_until = deadline;
        self.bytes.clear();
        serde_json::to_writer(&mut self.bytes, &payload).expect("serialize JSON response");
        &self.bytes
    }
}

impl PollCache {
    /// Capture the order and clone only changed records under the state lock.
    /// Rendering, watch evaluation and JSON encoding run after releasing it.
    pub fn history(&mut self, app: &Mutex<App>, tables: &Tables, wild: bool) -> &[u8] {
        let cache = if wild {
            &mut self.wild
        } else {
            &mut self.battles
        };
        let a = app.lock().unwrap_or_else(|e| e.into_inner());
        let version = a.core.version;
        if cache.reply.hit(&version, 0.0) {
            return &cache.reply.bytes;
        }
        if cache.generation != a.history_generation {
            cache.rows.clear();
            cache.generation = a.history_generation;
        }
        let header = if wild {
            json!({"ok":true,"version":version,"wild_seq":a.core.wild_seq,"settings":a.settings})
        } else {
            json!({"version":version,"source":"rust-v3-shadow","note":"","overlay_enabled":a.overlay_enabled,
                "overlay_auto_hide_secs":a.overlay_auto_hide_secs,"settings":a.settings,"watch":a.watch})
        };
        let records = if wild {
            &a.core.wild_captures
        } else {
            &a.core.battles
        };
        let watch = a.watch.clone();
        let mut next = HashMap::with_capacity(records.len());
        let mut order = Vec::with_capacity(records.len());
        let mut modified = Vec::new();
        for (index, record) in records.iter().enumerate() {
            let key = record["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|id| Key::Record(id.to_owned()))
                .unwrap_or(Key::Uncached(index));
            let id = if next.contains_key(&key) {
                Key::Uncached(index)
            } else {
                key
            };
            let rev = record["rev"].as_u64().unwrap_or(0);
            if let Some(row) = cache
                .rows
                .remove(&id)
                .filter(|r| r.0 == rev && rev > 0 && matches!(id, Key::Record(_)))
            {
                next.insert(id.clone(), row);
            } else {
                next.insert(id.clone(), (rev, Value::Null));
                modified.push((index, record.clone()));
            }
            order.push(id);
        }
        drop(a);
        for (index, b) in modified {
            let mut row = slim_battle(&b, tables);
            row["watch_eval"] = evaluate_watch(&watch, &row);
            next.get_mut(&order[index]).unwrap().1 = row;
        }
        cache.rows = next;
        let rows = order.iter().map(|id| &cache.rows[id].1).collect();
        let (battles, wild) = if wild {
            (None, Some(rows))
        } else {
            (Some(rows), None)
        };
        cache.reply.update(
            version,
            f64::INFINITY,
            HistoryReply {
                header,
                battles,
                wild,
            },
        )
    }
    pub fn meta(&mut self, app: &Mutex<App>, now: f64) -> &[u8] {
        let a = app.lock().unwrap_or_else(|e| e.into_inner());
        // The connection can go stale independently of the record version.
        let key = (a.core.version, a.connected, upstream_ok(&a, now));
        if self.meta.hit(&key, now) {
            return &self.meta.bytes;
        }
        let body = json!({
            "version": key.0, "connected": key.1, "upstream_ok": key.2,
            "overlay_enabled": a.overlay_enabled, "overlay_auto_hide_secs": a.overlay_auto_hide_secs,
            "watch": a.watch, "battles": a.core.battles.len(), "settings": a.settings,
            "wild_seq": a.core.wild_seq, "wild_total": a.core.wild_captures.len()
        });
        drop(a);
        self.meta.update(key, f64::INFINITY, body)
    }

    pub fn overlay(&mut self, app: &Mutex<App>, tables: &Tables, now: f64) -> &[u8] {
        let mut a = app.lock().unwrap_or_else(|e| e.into_inner());
        let version = a.core.version;
        if self.overlay.hit(&version, now) {
            return &self.overlay.bytes;
        }
        let App {
            core,
            presenter,
            settings,
            watch,
            ..
        } = &mut *a;
        let body = presenter.compose(core, tables, watch, settings, now);
        let deadline = presenter.next_change(settings);
        drop(a);
        self.overlay.update(version, deadline, body)
    }

    pub fn stats(&self) -> Value {
        json!({
            "meta": {"hits": self.meta.hits, "misses": self.meta.misses},
            "overlay": {"hits": self.overlay.hits, "misses": self.overlay.misses},
            "list": {"hits":self.battles.reply.hits,"misses":self.battles.reply.misses},
            "wild": {"hits":self.wild.reply.hits,"misses":self.wild.reply.misses}
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(bytes: &[u8]) -> Value {
        serde_json::from_slice(bytes).unwrap()
    }

    fn capture(app: &Mutex<App>, gid: u64, at: f64, mutation: u64) {
        let mut a = app.lock().unwrap();
        a.core.capture_outside_enabled = true;
        a.core.handle(
            &json!({"kind":"pet_acquired", "event":{"pet":{
                "gid":gid,"species":"测试精灵","mutation":mutation,
                "attributes":{"attack":{"talent":48}}
            }}}),
            at,
        );
    }

    #[test]
    fn meta_rechecks_connection_and_idle_threshold_even_on_same_version() {
        let app = Mutex::new(App {
            connected: true,
            last_recv: 1.0,
            ..App::default()
        });
        let mut cache = PollCache::default();
        assert_eq!(parse(cache.meta(&app, 1.0))["upstream_ok"], true);
        assert_eq!(parse(cache.meta(&app, 31.0))["upstream_ok"], true);
        assert_eq!(parse(cache.meta(&app, 31.1))["upstream_ok"], false);
        app.lock().unwrap().connected = false;
        assert_eq!(parse(cache.meta(&app, 32.0))["connected"], false);
        assert_eq!(cache.stats()["meta"], json!({"hits":1,"misses":3}));
    }

    #[test]
    fn overlay_cache_expires_on_row_timeout_idle_exit_and_mutation_dwell() {
        let app = Mutex::new(App::default());
        app.lock().unwrap().settings.capture_row_secs = 3.0;
        let t = Tables::default();
        let mut cache = PollCache::default();
        capture(&app, 1, 10.0, 0);
        assert_eq!(parse(cache.overlay(&app, &t, 10.0))["mode"], "standard");
        capture(&app, 2, 11.0, 0);
        assert_eq!(parse(cache.overlay(&app, &t, 11.0))["mode"], "list");
        assert_eq!(parse(cache.overlay(&app, &t, 13.99))["mode"], "list");
        assert_eq!(parse(cache.overlay(&app, &t, 14.0))["mode"], "hidden");
        assert_eq!(parse(cache.overlay(&app, &t, 19.0))["mode"], "standard");
        capture(&app, 3, 21.0, 1);
        assert_eq!(parse(cache.overlay(&app, &t, 21.0))["row"]["id"], "wild-3");
        assert_eq!(cache.overlay.valid_until, 36.0);
        cache.overlay(&app, &t, 36.0);
        assert!(cache.overlay.valid_until.is_infinite());
        assert_eq!(cache.stats()["overlay"], json!({"hits":1,"misses":6}));
    }

    #[test]
    fn protected_list_cache_consumes_idle_once_then_expires_at_double_ttl() {
        let app = Mutex::new(App::default());
        {
            let mut a = app.lock().unwrap();
            a.settings.capture_exit_secs = 2.;
            a.watch = crate::WatchConfig::from_value(
                json!({"enabled":true,"groups":[{"species":"测试精灵"}]}),
            )
            .unwrap()
            .cleaned();
        }
        let t = Tables::default();
        let mut cache = PollCache::default();
        for gid in 1..=7 {
            capture(&app, gid, 100. + gid as f64 * 0.1, 0);
        }
        let list = parse(cache.overlay(&app, &t, 101.));
        assert_eq!(list["rows"].as_array().unwrap().len(), 6);
        assert_eq!(list["rows"][0]["id"], "wild-1");
        assert_eq!(list["rows"][5]["id"], "wild-6");
        assert_eq!(app.lock().unwrap().core.wild_captures.len(), 7);
        assert_eq!(parse(cache.overlay(&app, &t, 103.))["mode"], "list");
        assert_eq!(cache.overlay.valid_until, 117.);
        assert_eq!(parse(cache.overlay(&app, &t, 116.99))["mode"], "list");
        assert_eq!(parse(cache.overlay(&app, &t, 117.))["mode"], "standard");
        assert!(cache.overlay.valid_until.is_infinite());
        assert_eq!(cache.stats()["overlay"], json!({"hits":1,"misses":3}));
    }

    #[test]
    fn history_keeps_order_updates_revisions_and_invalidates_rules() {
        let app = Mutex::new(App::default());
        let t = Tables::default();
        let mut cache = PollCache::default();
        let empty = parse(cache.history(&app, &t, false));
        assert_eq!(empty["battles"], json!([]));
        assert_eq!(empty["source"], "rust-v3-shadow");
        assert!(empty.get("wild").is_none());
        capture(&app, 1, 10.0, 0);
        capture(&app, 2, 11.0, 0);
        let initial = parse(cache.history(&app, &t, true));
        assert_eq!(initial["wild"][0]["id"], "wild-2");
        assert_eq!(initial["wild"][1]["id"], "wild-1");
        assert!(initial.get("battles").is_none());
        assert_eq!(initial, parse(cache.history(&app, &t, true)));
        capture(&app, 1, 12.0, 1);
        let next = parse(cache.history(&app, &t, true));
        assert_eq!(next["wild"][0]["id"], "wild-1");
        assert_eq!(next["wild"][0]["rev"], 2);
        assert_eq!(next["wild"][0]["mutation_tags"][0]["key"], "shiny");
        assert_eq!(next["wild"][1], initial["wild"][0]);
        {
            let mut a = app.lock().unwrap();
            a.watch = crate::WatchConfig::from_value(
                json!({"enabled":true,"groups":[{"species":"测试精灵"}]}),
            )
            .unwrap()
            .cleaned();
            a.core.wild_captures.truncate(1);
            a.history_generation += 1;
            a.core.version += 1;
        }
        let updated = parse(cache.history(&app, &t, true));
        assert_eq!(updated["wild"][0]["watch_eval"]["full"], true);
        assert_eq!(cache.wild.rows.len(), 1);
        assert_eq!(cache.stats()["wild"], json!({"hits":1,"misses":3}));
    }

    #[test]
    fn duplicate_legacy_ids_are_not_collapsed() {
        let app = Mutex::new(App::default());
        let mut cache = PollCache::default();
        let tables = Tables::default();
        {
            let mut a = app.lock().unwrap();
            a.core.battles = vec![
                json!({"id":"dup","rev":1,"species_hint":"甲"}),
                json!({"id":"dup","rev":1,"species_hint":"乙"}),
            ];
        }
        let initial = parse(cache.history(&app, &tables, false));
        assert_eq!(initial["battles"][0]["species"], "甲");
        assert_eq!(initial["battles"][1]["species"], "乙");
    }

    #[test]
    fn unchanged_polls_reuse_wire_bytes_until_version_changes() {
        let app = Mutex::new(App::default());
        let t = Tables::default();
        let mut cache = PollCache::default();
        capture(&app, 1, 10.0, 0);
        let meta = cache.meta(&app, 10.0).to_owned();
        let overlay = cache.overlay(&app, &t, 10.0).to_owned();
        for _ in 0..1000 {
            assert_eq!(cache.meta(&app, 10.1), meta);
            assert_eq!(cache.overlay(&app, &t, 10.1), overlay);
        }
        capture(&app, 2, 11.0, 0);
        assert_ne!(cache.meta(&app, 11.0), meta);
        assert_ne!(cache.overlay(&app, &t, 11.0), overlay);
        for key in ["meta", "overlay"] {
            assert_eq!(cache.stats()[key], json!({"hits":1000,"misses":2}));
        }
    }
}
