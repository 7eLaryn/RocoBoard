//! HTTP client + local UI preferences for the Rust 8787 backend.
use serde_json::Value;
use std::sync::OnceLock;
use std::time::Duration;

static HTTP: OnceLock<ureq::Agent> = OnceLock::new();

#[derive(Clone, PartialEq)]
pub struct Meta {
    pub version: u64,
    pub overlay_enabled: bool,
    pub overlay_auto_hide_secs: f64,
    pub settings: Value,
    pub connected: bool,
    pub upstream_ok: bool,
    pub watch: Value,
    pub battles: u64,
    pub wild_total: u64,
}

/// Lightweight change marker polled ~4x/s; only a version/config change triggers a full /api/list fetch.
pub fn fetch_meta(url: &str) -> Option<Meta> {
    let agent = agent();
    let resp = agent
        .get(&format!("{}/api/meta", url.trim_end_matches('/')))
        .call()
        .ok()?;
    let v = resp.into_json::<Value>().ok()?;
    Some(Meta {
        version: v.get("version").and_then(Value::as_u64).unwrap_or(0),
        overlay_enabled: v
            .get("overlay_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        overlay_auto_hide_secs: v
            .get("overlay_auto_hide_secs")
            .and_then(Value::as_f64)
            .unwrap_or(15.0),
        settings: v.get("settings").cloned().unwrap_or(Value::Null),
        connected: v.get("connected").and_then(Value::as_bool).unwrap_or(true),
        upstream_ok: v
            .get("upstream_ok")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        watch: v.get("watch").cloned().unwrap_or(Value::Null),
        wild_total: v["wild_total"].as_u64().unwrap_or(0),
        battles: v.get("battles").and_then(Value::as_u64).unwrap_or(0),
    })
}

/// Full normalized detail payload for one battle or out-of-battle capture.
pub fn fetch_battle(url: &str, id: &str) -> Result<Value, String> {
    // Diagnostic preview only: fixture maps ids to saved /api/battle payloads without touching live data.
    if let Ok(path) = std::env::var("GPUI_DASHBOARD_PREVIEW_DETAIL") {
        if let Ok(txt) = std::fs::read_to_string(path) {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if let Some(d) = v.get(id) {
                    return Ok(d.clone());
                }
            }
        }
    }
    let endpoint = format!("{}/api/battle/{}", url.trim_end_matches('/'), id);
    let resp = agent().get(&endpoint).call().map_err(|e| match e {
        ureq::Error::Status(404, _) => "没有找到这条记录的详情".to_string(),
        other => format!("详情读取失败: {}", other),
    })?;
    let v = resp
        .into_json::<Value>()
        .map_err(|e| format!("详情解析失败: {}", e))?;
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    if v.get("units").is_none() {
        return Err("详情数据不完整".to_string());
    }
    Ok(v)
}

pub const PREFS_PATH: &str = ".runtime/dashboard-prefs.txt";
pub const UI_PREFS_PATH: &str = ".runtime/dashboard-settings.json";

#[derive(Clone)]
pub struct UiPrefs {
    pub page_size: usize,
    pub hide_ended: bool,
    pub default_sort_asc: bool,
}
impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            page_size: 24,
            hide_ended: false,
            default_sort_asc: false,
        }
    }
}
pub fn load_ui_prefs() -> UiPrefs {
    let mut p = UiPrefs::default();
    if let Ok(s) = std::fs::read_to_string(UI_PREFS_PATH) {
        if let Ok(v) = serde_json::from_str::<Value>(&s) {
            let size = v.get("page_size").and_then(Value::as_u64).unwrap_or(24) as usize;
            if [12, 24, 36, 48].contains(&size) {
                p.page_size = size;
            }
            p.hide_ended = v
                .get("hide_ended")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            p.default_sort_asc = v
                .get("default_sort_asc")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        }
    }
    p
}
pub fn save_ui_prefs(p: &UiPrefs) {
    let _ = std::fs::create_dir_all(".runtime");
    let v = serde_json::json!({
        "page_size": p.page_size,
        "hide_ended": p.hide_ended,
        "default_sort_asc": p.default_sort_asc,
    });
    let _ = std::fs::write(
        UI_PREFS_PATH,
        serde_json::to_string_pretty(&v).unwrap_or_default(),
    );
}

pub fn load_saved_zoom() -> Option<f32> {
    std::fs::read_to_string(PREFS_PATH)
        .ok()?
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|z| z.is_finite())
        .map(|z| z.clamp(0.80, 1.30))
}
pub fn save_zoom(z: f32) {
    let _ = std::fs::create_dir_all(".runtime");
    let _ = std::fs::write(PREFS_PATH, format!("{:.2}", z));
}

#[derive(Clone)]
pub struct DashData {
    pub status: String,
    pub online: bool,
    pub rows: Vec<Value>,
    pub overlay_enabled: bool,
    pub overlay_auto_hide_secs: f64,
    pub settings: Value,
    pub version: u64,
    pub toolbox_connected: bool,
    pub upstream_ok: bool,
    pub watch: Value,
    pub wild: Vec<Value>,
    pub wild_complete: bool,
}

fn agent() -> &'static ureq::Agent {
    HTTP.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_millis(600))
            .timeout_read(Duration::from_secs(3))
            .build()
    })
}
pub fn offline(msg: String) -> DashData {
    DashData {
        online: false,
        status: msg,
        rows: vec![],
        overlay_enabled: true,
        overlay_auto_hide_secs: 15.0,
        settings: Value::Null,
        wild: vec![],
        wild_complete: false,
        version: 0,
        toolbox_connected: false,
        upstream_ok: false,
        watch: Value::Null,
    }
}

/// Load test rows without opening any connection to the active board.
pub fn preview_data() -> Option<DashData> {
    let path = std::env::var_os("GPUI_DASHBOARD_PREVIEW_WILD")?;
    let mut sample: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if !sample.is_object() {
        return None;
    }
    let mut data = offline("离线预览".into());
    if let Value::Array(rows) = sample["battles"].take() {
        data.rows = rows;
    }
    if let Value::Array(rows) = sample["wild"].take() {
        data.wild = rows;
        data.wild_complete = true;
    }
    data.settings = sample["settings"].take();
    data.watch = sample["watch"].take();
    Some(data)
}

pub(super) fn fetch_wild(url: &str) -> Option<Vec<Value>> {
    let mut response = agent()
        .get(&format!("{}/api/wild", url.trim_end_matches('/')))
        .call()
        .ok()?
        .into_json::<Value>()
        .ok()?;
    match response["wild"].take() {
        Value::Array(rows) => Some(rows),
        _ => None,
    }
}

pub fn fetch_data(url: &str, meta: Option<&Meta>) -> DashData {
    let agent = agent();
    let base = url.trim_end_matches('/');
    match agent.get(&format!("{}/api/list", base)).call() {
        Ok(resp) => match resp.into_json::<Value>() {
            Ok(mut v) => {
                let Value::Array(mut rows) = v["battles"].take() else {
                    return offline("战斗列表格式异常".into());
                };
                let version = v.get("version").and_then(Value::as_u64).unwrap_or(0);
                let toolbox_connected = meta.is_some_and(|m| m.connected);
                let upstream_ok = meta.is_some_and(|m| m.upstream_ok);
                let mut wild = fetch_wild(base);
                let mut settings = v["settings"].take();
                // Diagnostic preview only: render a saved wild-capture fixture without mutating live history.
                if let Ok(path) = std::env::var("GPUI_DASHBOARD_PREVIEW_WILD") {
                    if let Ok(txt) = std::fs::read_to_string(path) {
                        if let Ok(p) = serde_json::from_str::<Value>(&txt) {
                            if let Some(a) = p.get("wild").and_then(Value::as_array) {
                                wild = Some(a.clone());
                            }
                            if let Some(a) = p.get("battles").and_then(Value::as_array) {
                                rows = a.clone();
                            }
                            if let Some(s) = p.get("settings") {
                                settings = s.clone();
                            }
                        }
                    }
                }
                DashData {
                    online: true,
                    status: format!("已连接 · 8787 · v{} · {} 场", version, rows.len()),
                    rows,
                    overlay_enabled: v
                        .get("overlay_enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    overlay_auto_hide_secs: v
                        .get("overlay_auto_hide_secs")
                        .and_then(Value::as_f64)
                        .unwrap_or(15.0),
                    settings,
                    wild_complete: wild.is_some(),
                    wild: wild.unwrap_or_default(),
                    version,
                    toolbox_connected,
                    upstream_ok,
                    watch: v["watch"].take(),
                }
            }
            Err(e) => offline(format!("JSON 解析失败: {}", e)),
        },
        Err(e) => offline(format!("未连接 · 8787: {}", e)),
    }
}

pub fn fetch_token(url: &str) -> String {
    let agent = agent();
    if let Ok(resp) = agent
        .get(&format!("{}/api/token", url.trim_end_matches('/')))
        .set("X-Board-Client", "native")
        .call()
    {
        if let Ok(v) = resp.into_json::<Value>() {
            if let Some(t) = v["token"].as_str() {
                return t.to_owned();
            }
        }
    }
    // Older local servers predate the native endpoint.
    let Ok(resp) = agent.get(&format!("{}/", url.trim_end_matches('/'))).call() else {
        return String::new();
    };
    let Ok(html) = resp.into_string() else {
        return String::new();
    };
    let key = "window.__BOARD_TOKEN__=\"";
    let Some(pos) = html.find(key) else {
        return String::new();
    };
    let rest = &html[pos + key.len()..];
    rest.find('"')
        .map(|end| rest[..end].to_string())
        .unwrap_or_default()
}
pub fn post_control(url: &str, token: &str, path: &str) -> Result<Value, String> {
    agent()
        .post(&format!("{}{}", url.trim_end_matches('/'), path))
        .set("X-Board-Token", token)
        .send_string("")
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()))
}
pub fn post_json(url: &str, token: &str, path: &str, body: &Value) -> Result<Value, String> {
    agent()
        .post(&format!("{}{}", url.trim_end_matches('/'), path))
        .set("X-Board-Token", token)
        .send_string(&body.to_string())
        .map_err(|e| e.to_string())
        .and_then(|r| r.into_json::<Value>().map_err(|e| e.to_string()))
}
