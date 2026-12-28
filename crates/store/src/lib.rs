//! SQLite persistence for the local board: snapshot + bounded event journal.
use battle_core::State;
use rusqlite::{params, Connection};
use serde_json::Value;
use std::cell::Cell;

const EVENT_RETENTION: i64 = 20_000;
const PRUNE_EVERY: u64 = 256;

pub struct Store {
    conn: Connection,
    inserts: Cell<u64>,
}

impl Store {
    pub fn open(path: &str) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS snapshots (id INTEGER PRIMARY KEY AUTOINCREMENT, saved_at REAL NOT NULL, state TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS events (id INTEGER PRIMARY KEY AUTOINCREMENT, received_at REAL NOT NULL, kind TEXT NOT NULL, payload TEXT NOT NULL);
             CREATE INDEX IF NOT EXISTS events_received_at ON events(received_at);"
        ).map_err(|e| e.to_string())?;
        Ok(Self {
            conn,
            inserts: Cell::new(0),
        })
    }
    pub fn save_state(&self, state: &State, saved_at: f64) -> Result<(), String> {
        let txt = serde_json::to_string(state).map_err(|e| e.to_string())?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO snapshots(saved_at,state) VALUES (?1,?2)",
            params![saved_at, txt],
        )
        .map_err(|e| e.to_string())?;
        // Keep only the newest snapshot so cleared/pruned history is not retained in older copies.
        tx.execute("DELETE FROM snapshots WHERE id < last_insert_rowid()", [])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    }
    pub fn load_latest(&self) -> Option<State> {
        let txt: String = self
            .conn
            .query_row(
                "SELECT state FROM snapshots ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .ok()?;
        serde_json::from_str(&txt).ok()
    }
    pub fn append_event(&self, ev: &Value, received_at: f64) -> Result<(), String> {
        let kind = ev.get("kind").and_then(Value::as_str).unwrap_or("");
        let txt = ev.to_string();
        self.conn
            .execute(
                "INSERT INTO events(received_at,kind,payload) VALUES (?1,?2,?3)",
                params![received_at, kind, txt],
            )
            .map_err(|e| e.to_string())?;
        let n = self.inserts.get() + 1;
        self.inserts.set(n);
        if n.is_multiple_of(PRUNE_EVERY) {
            self.conn
                .execute(
                    "DELETE FROM events WHERE id NOT IN (SELECT id FROM events ORDER BY id DESC LIMIT ?1)",
                    params![EVENT_RETENTION],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    pub fn event_count(&self) -> i64 {
        self.conn
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
            .unwrap_or(0)
    }
    pub fn event_count_before(&self, cutoff: f64) -> i64 {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE received_at < ?1",
                params![cutoff],
                |r| r.get(0),
            )
            .unwrap_or(0)
    }
    pub fn prune_events_before(&self, cutoff: f64) -> Result<usize, String> {
        self.conn
            .execute("DELETE FROM events WHERE received_at < ?1", params![cutoff])
            .map_err(|e| e.to_string())
    }
    pub fn clear_events(&self) -> Result<usize, String> {
        self.conn
            .execute("DELETE FROM events", [])
            .map_err(|e| e.to_string())
    }
    pub fn prune_oldest_events(&self, keep: i64) -> Result<usize, String> {
        self.conn.execute("DELETE FROM events WHERE id NOT IN (SELECT id FROM events ORDER BY id DESC LIMIT ?1)", params![keep.max(0)]).map_err(|e| e.to_string())
    }
    /// Reclaim freed pages and fold WAL back into the main database file.
    pub fn compact(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .map_err(|e| e.to_string())
    }
    pub fn file_bytes(path: &str) -> u64 {
        [
            path.to_string(),
            format!("{}-wal", path),
            format!("{}-shm", path),
        ]
        .iter()
        .filter_map(|p| std::fs::metadata(p).ok())
        .map(|m| m.len())
        .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sqlite_roundtrip_snapshot_and_events() {
        let path = std::env::temp_dir().join(format!(
            "dsh-rust-shadow-test-{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let path_s = path.to_str().unwrap().to_string();
        let st = Store::open(&path_s).unwrap();
        assert!(st.load_latest().is_none());
        let mut s = State::new();
        s.version = 7;
        s.battles = vec![json!({"id":"x","rev":1})];
        st.save_state(&s, 123.0).unwrap();
        let loaded = st.load_latest().unwrap();
        assert_eq!(loaded.version, 7);
        assert_eq!(loaded.battles.len(), 1);
        s.version = 8;
        st.save_state(&s, 124.0).unwrap();
        assert_eq!(st.load_latest().unwrap().version, 8);
        let remaining: u64 = st
            .conn
            .query_row("SELECT COUNT(*) FROM snapshots", [], |row| row.get(0))
            .unwrap();
        assert_eq!(remaining, 1);
        st.append_event(&json!({"kind":"dice_enter","event":{}}), 1.0)
            .unwrap();
        assert_eq!(st.event_count(), 1);
        st.append_event(&json!({"kind":"dice_settle"}), 3.0)
            .unwrap();
        assert_eq!(st.prune_events_before(3.0).unwrap(), 1);
        assert_eq!(st.event_count(), 1);
        drop(st);
        let _ = std::fs::remove_file(&path);
    }
}
