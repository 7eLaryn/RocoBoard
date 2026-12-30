//! Persistent runtime settings shared by dashboard, overlay and history retention.
use serde::{Deserialize, Serialize};
use serde_json::Value;

fn d_true() -> bool {
    true
}
fn d_hide() -> f64 {
    15.0
}
fn d_overlay_minimal_mode() -> String {
    "off".into()
}
fn d_previous_gap() -> f64 {
    10.0
}
fn d_entry() -> f64 {
    3.0
}
fn d_row() -> f64 {
    8.0
}
fn d_exit() -> f64 {
    8.0
}
fn d_bytes() -> u64 {
    100 * 1024 * 1024
}
fn d_records() -> u64 {
    2000
}
fn d_unit() -> String {
    "MB".into()
}
fn d_days() -> f64 {
    7.0
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RuntimeSettings {
    pub overlay_enabled: bool,
    pub reduce_motion: bool,
    pub overlay_auto_hide_secs: f64,
    /// Display mode: `"off"` standard cards/list, `"line"` a one-row summary
    /// for both battles and wild captures. The removed legacy `"orb"` value is
    /// migrated to `"line"` so an existing minimal-overlay preference is kept.
    pub overlay_minimal_mode: String,
    pub capture_outside_enabled: bool,
    pub capture_entry_secs: f64,
    pub capture_row_secs: f64,
    pub capture_exit_secs: f64,
    /// During an active battle, keep one compact row showing only the immediately previous battle's captured pet.
    pub battle_previous_capture_row: bool,
    /// Hide that strip when the gap from the previous battle's end to this battle is longer than this many seconds.
    pub battle_previous_capture_gap_secs: f64,
    pub history_max_bytes: u64,
    pub history_max_records: u64,
    pub history_size_unit: String,
    pub history_retention_days: f64,
}
impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            overlay_enabled: d_true(),
            reduce_motion: false,
            overlay_auto_hide_secs: d_hide(),
            overlay_minimal_mode: d_overlay_minimal_mode(),
            capture_outside_enabled: true,
            capture_entry_secs: d_entry(),
            capture_row_secs: d_row(),
            capture_exit_secs: d_exit(),
            battle_previous_capture_row: true,
            battle_previous_capture_gap_secs: d_previous_gap(),
            history_max_bytes: d_bytes(),
            history_max_records: d_records(),
            history_size_unit: d_unit(),
            history_retention_days: d_days(),
        }
    }
}
fn tenth(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
impl RuntimeSettings {
    pub fn cleaned(mut self) -> Self {
        self.overlay_auto_hide_secs = tenth(self.overlay_auto_hide_secs.clamp(0.5, 300.0));
        self.capture_entry_secs = tenth(self.capture_entry_secs.clamp(0.1, 60.0));
        self.capture_row_secs = tenth(self.capture_row_secs.clamp(0.5, 120.0));
        self.capture_exit_secs = tenth(self.capture_exit_secs.clamp(0.1, 120.0));
        self.battle_previous_capture_gap_secs =
            tenth(self.battle_previous_capture_gap_secs.clamp(0.1, 3600.0));
        self.history_retention_days = tenth(self.history_retention_days.clamp(0.1, 3650.0));
        self.history_max_bytes = self
            .history_max_bytes
            .clamp(1024 * 1024, 1024 * 1024 * 1024 * 64);
        self.history_max_records = self.history_max_records.clamp(10, 100_000);
        if !matches!(self.history_size_unit.as_str(), "B" | "KB" | "MB") {
            self.history_size_unit = "MB".into();
        }
        if self.overlay_minimal_mode == "orb" {
            self.overlay_minimal_mode = "line".into();
        }
        if !matches!(self.overlay_minimal_mode.as_str(), "off" | "line") {
            self.overlay_minimal_mode = d_overlay_minimal_mode();
        }
        self
    }
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .map(|v| Self::from_value(&v))
            .unwrap_or_default()
    }
    pub fn save(&self, path: &std::path::Path) -> Result<(), String> {
        std::fs::write(
            path,
            serde_json::to_string_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
    pub fn from_value(v: &Value) -> Self {
        let mut s = RuntimeSettings::default();
        s.apply_json(v);
        s.cleaned()
    }
    /// Apply partial JSON; unknown keys ignored. Supports legacy `overlay` bool alias.
    pub fn apply_json(&mut self, v: &Value) {
        let Some(o) = v.as_object() else { return };
        let b = |k: &str| o.get(k).and_then(Value::as_bool);
        if let Some(x) = b("reduce_motion") {
            self.reduce_motion = x;
        }
        if let Some(x) = b("overlay_enabled") {
            self.overlay_enabled = x;
        }
        if let Some(x) = b("overlay") {
            self.overlay_enabled = x;
        }
        if let Some(x) = b("capture_outside_enabled") {
            self.capture_outside_enabled = x;
        }
        if let Some(x) = b("battle_previous_capture_row") {
            self.battle_previous_capture_row = x;
        }
        let f = |k: &str| {
            o.get(k).and_then(|x| {
                x.as_f64()
                    .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
                    .filter(|v| v.is_finite())
            })
        };
        if let Some(x) = f("overlay_auto_hide_secs") {
            self.overlay_auto_hide_secs = x;
        }
        if let Some(x) = o.get("overlay_minimal_mode").and_then(Value::as_str) {
            self.overlay_minimal_mode = x.to_ascii_lowercase();
        }
        if let Some(x) = f("capture_entry_secs") {
            self.capture_entry_secs = x;
        }
        if let Some(x) = f("capture_row_secs") {
            self.capture_row_secs = x;
        }
        if let Some(x) = f("capture_exit_secs") {
            self.capture_exit_secs = x;
        }
        if let Some(x) = f("battle_previous_capture_gap_secs") {
            self.battle_previous_capture_gap_secs = x;
        }
        if let Some(x) = f("history_retention_days") {
            self.history_retention_days = x;
        }
        if let Some(x) = o
            .get("history_max_records")
            .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
        {
            self.history_max_records = x;
        }
        // Size can be supplied in canonical bytes or as a value + unit pair.
        if let Some(x) = o
            .get("history_max_bytes")
            .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
        {
            self.history_max_bytes = x;
        } else if let Some(val) = f("history_max_value") {
            let unit = o
                .get("history_size_unit")
                .and_then(Value::as_str)
                .unwrap_or(self.history_size_unit.as_str());
            let mult = match unit {
                "B" => 1.0,
                "KB" => 1024.0,
                _ => 1024.0 * 1024.0,
            };
            self.history_max_bytes = (val * mult).round().max(0.0) as u64;
            self.history_size_unit = unit.to_string();
        }
        if let Some(u) = o.get("history_size_unit").and_then(Value::as_str) {
            if matches!(u, "B" | "KB" | "MB") {
                self.history_size_unit = u.to_string();
            }
        }
        *self = self.clone().cleaned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn settings_defaults_precision_and_units() {
        let d = RuntimeSettings::default();
        assert_eq!(d.history_max_bytes, 100 * 1024 * 1024);
        assert_eq!(d.history_max_records, 2000);
        assert_eq!(d.history_retention_days, 7.0);
        assert!(
            d.capture_outside_enabled,
            "default follows user's current runtime value"
        );
        assert_eq!(d.overlay_auto_hide_secs, 15.0);
        assert_eq!(d.overlay_minimal_mode, "off");
        assert_eq!(d.capture_entry_secs, 3.0);
        assert_eq!(d.capture_row_secs, 8.0);
        assert_eq!(d.capture_exit_secs, 8.0);
        assert_eq!(d.battle_previous_capture_gap_secs, 10.0);
        assert!(
            d.battle_previous_capture_row,
            "previous-battle capture strip defaults on"
        );
        let mut s = d.clone();
        s.apply_json(&json!({"overlay_auto_hide_secs":12.34,"capture_entry_secs":2.06,"capture_outside_enabled":false,"battle_previous_capture_row":false,"battle_previous_capture_gap_secs":7.34,"history_max_value":2048,"history_size_unit":"KB"}));
        assert!(!s.battle_previous_capture_row);
        assert_eq!(s.battle_previous_capture_gap_secs, 7.3);
        s.apply_json(&json!({"battle_previous_capture_row":true}));
        assert!(s.battle_previous_capture_row);
        assert_eq!(s.overlay_auto_hide_secs, 12.3);
        assert_eq!(s.capture_entry_secs, 2.1);
        assert!(!s.capture_outside_enabled);
        assert_eq!(s.history_max_bytes, 2048 * 1024);
        assert_eq!(s.history_size_unit, "KB");
        let old = RuntimeSettings::from_value(&json!({"overlay_enabled":false}));
        assert!(!old.overlay_enabled);
        assert!(!old.reduce_motion);
        assert!(RuntimeSettings::from_value(&json!({"reduce_motion":true})).reduce_motion);
        assert_eq!(old.history_max_records, 2000);
        // Legacy files omit the field; valid modes survive cleaning, typo/garbage is off.
        assert_eq!(old.overlay_minimal_mode, "off");
        let mut m = RuntimeSettings::default();
        m.apply_json(&json!({"overlay_minimal_mode":" Orb "}));
        assert_eq!(m.overlay_minimal_mode, "off");
        m.apply_json(&json!({"overlay_minimal_mode":"LINE"}));
        assert_eq!(m.overlay_minimal_mode, "line");
        // The retired orb feature migrates to the remaining one-line minimal mode.
        m.apply_json(&json!({"overlay_minimal_mode":"orb"}));
        assert_eq!(m.overlay_minimal_mode, "line");
        assert_eq!(
            RuntimeSettings::from_value(&json!({"overlay_minimal_mode":"ORB"}))
                .overlay_minimal_mode,
            "line"
        );
        m.apply_json(&json!({"overlay_minimal_mode":"off"}));
        assert_eq!(m.overlay_minimal_mode, "off");
        m.apply_json(&json!({"overlay_minimal_mode":123}));
        assert_eq!(m.overlay_minimal_mode, "off");
        let json = serde_json::to_value(&m).unwrap();
        assert_eq!(json["overlay_minimal_mode"], "off");
    }
}
