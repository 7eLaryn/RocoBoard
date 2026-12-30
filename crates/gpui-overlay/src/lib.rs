//! GPUI overlay replacing the Tk overlay. Transparent topmost card fed by the Rust 8787 API.

use board_style::placement::{self, Layout};
use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, rgb, size, App, Bounds, Context,
    Render, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowKind, WindowOptions,
};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

mod minimal;
mod motion;

const WINDOW_TITLE: &str = "Battle Board Overlay";
static HTTP: OnceLock<ureq::Agent> = OnceLock::new();

static ROW_INDEX: AtomicUsize = AtomicUsize::new(0);
static ROW_ID: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static DEBUG_MEDALS: AtomicUsize = AtomicUsize::new(0);
static DEBUG_MODE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

struct OverlayCard {
    row: Value,
    url: String,
    fetched: String,
    layout: Layout,
    body: Option<gpui::Entity<card::Body>>,
    clock: std::time::Instant,
    rim_pending: bool,
    last_move: Option<std::time::Instant>,
    reduce_motion: bool,
    mode: String,
    minimal: String,
    rows: Vec<Value>,
    list_motion: Vec<motion::MovingRow>,
    extra: Value,
}

fn fetch_overlay_state(url: &str) -> Value {
    // Preview/diagnostic only: `GPUI_OVERLAY_PREVIEW_STATE` points to a saved overlay-state JSON.
    if let Ok(path) = std::env::var("GPUI_OVERLAY_PREVIEW_STATE") {
        return std::fs::read_to_string(path)
            .ok()
            .and_then(|txt| serde_json::from_str::<Value>(txt.trim_start_matches('\u{feff}')).ok())
            .unwrap_or(Value::Null);
    }
    let agent = HTTP.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_millis(800))
            .timeout_read(Duration::from_secs(2))
            .build()
    });
    match agent
        .get(&format!("{}/api/overlay-state", url.trim_end_matches('/')))
        .call()
    {
        Ok(r) => r.into_json::<Value>().unwrap_or(Value::Null),
        Err(e) => serde_json::json!({"offline": e.to_string()}),
    }
}

fn fetch_row(url: &str) -> (Value, String, bool, f64, String) {
    let agent = HTTP.get_or_init(|| {
        ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_millis(800))
            .timeout_read(Duration::from_secs(2))
            .build()
    });
    let wanted_now = ROW_ID.lock().ok().and_then(|g| g.clone());
    let fast = wanted_now.is_none() && ROW_INDEX.load(Ordering::Relaxed) == 0;
    let endpoint = if fast { "/api/latest" } else { "/api/list" };
    match agent
        .get(&format!("{}{}", url.trim_end_matches('/'), endpoint))
        .call()
    {
        Ok(r) => match r.into_json::<Value>() {
            Ok(v) => {
                let wanted = ROW_ID.lock().ok().and_then(|g| g.clone());
                let picked = v
                    .get("battles")
                    .and_then(Value::as_array)
                    .and_then(|a| {
                        if let Some(id) = wanted.as_deref() {
                            a.iter()
                                .find(|b| b.get("id").and_then(Value::as_str) == Some(id))
                                .cloned()
                        } else {
                            a.get(ROW_INDEX.load(Ordering::Relaxed)).cloned()
                        }
                    })
                    .unwrap_or(Value::Null);
                (
                    picked,
                    format!("v{}", v.get("version").and_then(Value::as_u64).unwrap_or(0)),
                    v.get("overlay_enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    v.get("overlay_auto_hide_secs")
                        .and_then(Value::as_f64)
                        .unwrap_or(15.0)
                        .clamp(0.5, 300.0),
                    v.get("overlay_minimal_mode")
                        .or_else(|| {
                            v.get("settings")
                                .and_then(|s| s.get("overlay_minimal_mode"))
                        })
                        .and_then(Value::as_str)
                        .unwrap_or("off")
                        .to_string(),
                )
            }
            Err(e) => (
                Value::Null,
                format!("json err: {}", e),
                true,
                15.0,
                "off".into(),
            ),
        },
        Err(e) => (
            Value::Null,
            format!("offline: {}", e),
            true,
            15.0,
            "off".into(),
        ),
    }
}

mod win;
// Logical pixels at 100%. The GPUI rem size and the native client area change together.
fn dp(n: f32) -> gpui::Rems {
    gpui::rems(n / 16.)
}

fn overlay_height(list: bool, previous: bool) -> f32 {
    if list {
        motion::LIST_HEIGHT
    } else if previous {
        216.
    } else {
        placement::CARD_HEIGHT
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct OverlayShape {
    width: f32,
    height: f32,
}

fn overlay_shape(
    mode: &str,
    row: &Value,
    rows: &[Value],
    extra: &Value,
    minimal_mode: &str,
) -> OverlayShape {
    if let Some(line_row) = minimal::display_row(minimal_mode, mode, row, rows) {
        return OverlayShape {
            width: minimal::line_width(line_row),
            height: minimal::LINE_HEIGHT,
        };
    }
    let list = mode == "list" && !rows.is_empty();
    OverlayShape {
        width: placement::CARD_WIDTH,
        height: overlay_height(list, !extra.is_null()),
    }
}
fn overlay_hotkey() -> Option<String> {
    placement::hotkey()
}
fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("—").to_string()
}
fn str_list(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}
// Cache lookups across animation frames. The icon root is optional in standalone builds.
fn icon_path(rel: &str) -> Option<PathBuf> {
    use std::{
        cell::RefCell,
        collections::HashMap,
        path::{Component, Path},
    };
    thread_local! {
        static CACHE: RefCell<HashMap<String,Option<PathBuf>>> = RefCell::default();
    }
    let relative = rel.strip_prefix("icons/").unwrap_or(rel);
    CACHE.with_borrow_mut(|cache| {
        if let Some(found) = cache.get(relative) {
            return found.clone();
        }
        if relative.is_empty()
            || Path::new(relative)
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            return None;
        }
        let path = ["resources/icons", "3-战斗看板/icons"]
            .into_iter()
            .map(|base| Path::new(base).join(relative))
            .find(|path| path.is_file());
        cache.insert(relative.to_owned(), path.clone());
        path
    })
}

fn medal_count(row: &Value) -> usize {
    ["medals", "medal_names"]
        .iter()
        .filter_map(|k| row[*k].as_array().map(Vec::len))
        .max()
        .unwrap_or(0)
}
use board_style::mutation::label as mutation_label;

fn hex_color(hex: &str) -> Option<u32> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        u32::from_str_radix(h, 16).ok()
    } else {
        None
    }
}

/// Show active encounters, captures and medal-bearing rows.
fn overlay_eligible(row: &Value) -> bool {
    if medal_count(row) > 0 {
        return true;
    }
    let pet_state = row.get("pet_state").and_then(Value::as_str).unwrap_or("");
    // Captured pets stay for the normal dwell even after leaving battle (or once the capture settles).
    if pet_state == "caught" {
        return true;
    }
    // While a battle is active, entering it always shows the card; reveal only swaps its state in place.
    // As soon as the player leaves the battle, an uncaptured card hides immediately even if a shield was broken.
    row.get("in_battle")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

// Battle and wild captures have independent sequence counters. A list has no
// popup_seq, so a mode transition must itself count as a new presentation.
#[derive(Debug, Eq, PartialEq)]
enum Popup {
    List,
    Card(Option<String>, Option<i64>),
}

fn popup(row: &Value, list: bool, force: bool) -> Option<Popup> {
    if list {
        Some(Popup::List)
    } else if force || overlay_eligible(row) {
        Some(Popup::Card(
            row["id"].as_str().map(str::to_owned),
            row["popup_seq"].as_i64(),
        ))
    } else {
        None
    }
}

// A timeout or manual hide persists across unchanged polls. Only a new
// presentation, re-enabling the overlay or a hotkey can bring it back.
struct Visibility {
    current: Option<Popup>,
    visible: bool,
    dwell: Duration,
    until: std::time::Instant,
}

impl Visibility {
    fn update(
        &mut self,
        now: std::time::Instant,
        key: Option<Popup>,
        enabled: bool,
        hotkey: bool,
        timed: bool,
        secs: f64,
    ) {
        if !enabled {
            self.current = None;
            self.visible = false;
            return;
        }
        let dwell = Duration::from_secs_f64(secs.clamp(0.5, 300.));
        if self.current != key {
            self.visible = key.is_some();
            self.current = key;
            self.until = now + dwell;
        }
        if self.dwell != dwell {
            self.dwell = dwell;
            self.until = now + dwell;
        }
        if hotkey {
            self.visible = !self.visible;
            self.until = now + dwell;
        }
        if timed && now >= self.until {
            self.visible = false;
        }
    }
}
struct OverlayStartup {
    mode: String,
    rows: Vec<Value>,
    extra: Value,
    minimal: String,
}

impl OverlayCard {
    fn new(
        row: Value,
        url: String,
        fetched: String,
        startup: OverlayStartup,
        cx: &mut Context<Self>,
    ) -> Self {
        let OverlayStartup {
            mode,
            rows,
            extra,
            minimal,
        } = startup;
        let dwell = Duration::from_secs(15);
        let current = popup(&row, mode == "list" && !rows.is_empty(), !extra.is_null());
        let mut visibility = Visibility {
            visible: current.is_some(),
            current,
            dwell,
            until: std::time::Instant::now() + dwell,
        };
        let initial_shape = overlay_shape(&mode, &row, &rows, &extra, &minimal);
        let layout = Layout::load().unwrap_or_default();
        let mut applied = layout;
        let mut clickthrough_set = false;
        let mut last_size_state = None;
        let mut next_config = std::time::Instant::now();
        cx.spawn(async move |this, cx| loop {
            if !clickthrough_set && win::set_click_through(true) {
                clickthrough_set = true;
                win::remove_native_frame();
                win::place(applied, initial_shape.width, initial_shape.height);
                if visibility.visible {
                    win::show();
                } else {
                    win::hide();
                }
            }
            if last_size_state.is_some() {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let Ok(url) = this.update(cx, |this, _| this.url.clone()) else {
                break;
            };
            let debug_selector = ROW_ID.lock().ok().map(|g| g.is_some()).unwrap_or(false)
                || ROW_INDEX.load(Ordering::Relaxed) != 0;
            let nr: Value;
            let nf: String;
            let mut enabled = true;
            let mut auto_hide_secs = 15.0f64;
            let mut mode = "standard".to_string();
            let mut minimal_mode = "off".to_string();
            let mut rows: Vec<Value> = Vec::new();
            let mut extra = Value::Null;
            let mut force_show = false;
            let mut reduce_motion = false;
            if debug_selector {
                let req_url = url.clone();
                let (r, f, en, secs, minimal) = cx
                    .background_executor()
                    .spawn(async move { fetch_row(&req_url) })
                    .await;
                nr = r;
                nf = f;
                enabled = en;
                auto_hide_secs = secs;
                minimal_mode = minimal;
            } else {
                let req_url = url.clone();
                let mut st = cx
                    .background_executor()
                    .spawn(async move { fetch_overlay_state(&req_url) })
                    .await;
                if !st.is_object() || st.get("offline").is_some() {
                    nf = "offline".into();
                    nr = Value::Null;
                } else {
                    reduce_motion = st["reduce_motion"].as_bool().unwrap_or(false);
                    enabled = st
                        .get("overlay_enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    auto_hide_secs = st
                        .get("overlay_auto_hide_secs")
                        .and_then(Value::as_f64)
                        .unwrap_or(15.0);
                    mode = st
                        .get("mode")
                        .and_then(Value::as_str)
                        .unwrap_or("standard")
                        .to_string();
                    minimal_mode = st
                        .get("overlay_minimal_mode")
                        .and_then(Value::as_str)
                        .unwrap_or("off")
                        .to_string();
                    nr = st["row"].take();
                    if let Value::Array(items) = st["rows"].take() {
                        rows = items;
                    }
                    extra = st["extra"].take();
                    force_show = st
                        .get("force_show")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    nf = format!(
                        "v{}",
                        st.get("version").and_then(Value::as_u64).unwrap_or(0)
                    );
                }
            }
            let list_mode = mode == "list" && !rows.is_empty();
            let line_summary = minimal::display_row(&minimal_mode, &mode, &nr, &rows).is_some();
            let shape = overlay_shape(&mode, &nr, &rows, &extra, &minimal_mode);
            let refresh_config = std::time::Instant::now() >= next_config;
            let previous = applied;
            if refresh_config {
                next_config = std::time::Instant::now() + Duration::from_millis(500);
                // Retain valid placement while a file is being edited.
                if let Some(layout) = Layout::load() {
                    applied = layout;
                }
            }
            let geometry_changed = last_size_state != Some(shape) || previous.zoom != applied.zoom;
            if clickthrough_set && (geometry_changed || previous != applied || refresh_config) {
                win::place(applied, shape.width, shape.height);
            }
            last_size_state = Some(shape);
            let was_visible = visibility.visible;
            visibility.update(
                std::time::Instant::now(),
                popup(&nr, list_mode, force_show),
                enabled,
                win::take_hotkey(),
                !list_mode && (extra.is_null() || line_summary),
                auto_hide_secs,
            );
            if !visibility.visible && (was_visible || win::is_visible()) {
                win::hide();
            } else if visibility.visible && (!was_visible || !win::is_visible()) {
                win::show();
            }
            if this
                .update_in(cx, |this, window, cx| {
                    if this.layout.zoom != applied.zoom {
                        window.set_rem_size(px(16. * applied.zoom));
                    }
                    if geometry_changed && visibility.visible {
                        cx.on_next_frame(window, |_, window, cx| {
                            window.refresh();
                            cx.notify();
                        });
                    }
                    let changed = this.layout != applied
                        || this.reduce_motion != reduce_motion
                        || this.mode != mode
                        || this.minimal != minimal_mode
                        || this.row != nr
                        || this.extra != extra
                        || this.rows != rows
                        || (mode != "list" && nr.is_null() && this.fetched != nf);
                    if !changed && was_visible == visibility.visible {
                        return;
                    }
                    if changed {
                        this.body = None;
                    }
                    this.layout = applied;
                    if mode == "list" && (this.mode != "list" || this.rows != rows) {
                        this.last_move = Some(std::time::Instant::now());
                        if this.mode != "list" || this.list_motion.is_empty() {
                            this.list_motion = motion::initial(&rows);
                        } else {
                            motion::sync(&mut this.list_motion, &rows);
                        }
                    } else if mode != "list" {
                        this.list_motion.clear();
                        this.last_move = None;
                    }
                    this.reduce_motion = reduce_motion;
                    if reduce_motion || !visibility.visible {
                        this.last_move = None;
                        motion::settle(&mut this.list_motion);
                    }
                    this.mode = mode;
                    this.minimal = minimal_mode;
                    this.rows = rows;
                    this.row = nr;
                    this.extra = extra;
                    this.fetched = nf;
                    if visibility.visible && (changed || !was_visible) {
                        cx.notify();
                    }
                })
                .is_err()
            {
                break;
            }
        })
        .detach();
        let list_motion = if mode == "list" && !rows.is_empty() {
            motion::initial(&rows)
        } else {
            Vec::new()
        };
        Self {
            row,
            url,
            fetched,
            layout,
            body: None,
            clock: std::time::Instant::now(),
            rim_pending: false,
            last_move: (!list_motion.is_empty()).then(std::time::Instant::now),
            reduce_motion: false,
            mode,
            minimal,
            rows,
            list_motion,
            extra,
        }
    }
}
mod fx;
use board_style::{fx_mode, nick_color_for_mode, rgb_hsla};
use fx::type_color;
fn pct_text(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_f64)
        .filter(|x| x.is_finite())
        .map(|x| {
            let value = (x.clamp(0., 100.) * 10.).round() / 10.;
            if value == 100. {
                "100%".to_owned()
            } else {
                format!("{value:.1}%")
            }
        })
}
fn bonus_items(v: &Value) -> Vec<(String, Option<i64>)> {
    let vals = v.get("bonus_vals").and_then(Value::as_object);
    v.get("bonus")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|nm| {
                    let val = vals
                        .and_then(|o| o.get(nm))
                        .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)));
                    (nm.to_string(), val)
                })
                .collect()
        })
        .unwrap_or_default()
}
fn stat_icon(name: &str) -> Option<PathBuf> {
    let file = match name {
        "生命" => "ui_pet_attribute_01_png.webp",
        "物攻" => "ui_pet_attribute_02_png.webp",
        "物防" | "防御" => "ui_pet_attribute_03_png.webp",
        "魔攻" => "ui_pet_attribute_04_png.webp",
        "魔防" => "ui_pet_attribute_05_png.webp",
        "速度" => "ui_pet_attribute_06_png.webp",
        _ => return None,
    };
    icon_path(&format!("filter/{file}"))
}

mod card;
mod compact;

pub fn run() {
    let mut url = "http://127.0.0.1:8787".to_string();
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    let server = match win::ServerProcess::from_args(&args) {
        Ok(server) => server,
        Err(error) => {
            eprintln!("Cannot monitor --server-pid: {error}");
            return;
        }
    };
    if let Some(i) = args.iter().position(|x| x == "--url") {
        if let Some(v) = args.get(i + 1) {
            url = v.clone();
        }
    }
    if let Some(i) = args.iter().position(|x| x == "--row-index") {
        if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
            ROW_INDEX.store(v, Ordering::Relaxed);
        }
    }
    if let Some(i) = args.iter().position(|x| x == "--row-id") {
        if let Some(v) = args.get(i + 1) {
            if let Ok(mut g) = ROW_ID.lock() {
                *g = Some(v.clone());
            }
        }
    }
    if let Some(i) = args.iter().position(|x| x == "--debug-medals") {
        if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<usize>().ok()) {
            DEBUG_MEDALS.store(v.min(16), Ordering::Relaxed);
        }
    }
    if let Some(i) = args.iter().position(|x| x == "--debug-mode") {
        if let Some(v) = args.get(i + 1) {
            if let Ok(mut g) = DEBUG_MODE.lock() {
                *g = Some(v.clone());
            }
        }
    }
    let preview = std::env::var_os("GPUI_OVERLAY_PREVIEW_STATE").is_some();
    let init = fetch_overlay_state(&url);
    #[cfg(windows)]
    if server.as_ref().is_some_and(|process| !process.running()) {
        return;
    }
    let row = init.get("row").cloned().unwrap_or(Value::Null);
    let rows = init
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let extra = init.get("extra").cloned().unwrap_or(Value::Null);
    let mode = init
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("standard")
        .to_string();
    let minimal_mode = init
        .get("overlay_minimal_mode")
        .and_then(Value::as_str)
        .unwrap_or("off")
        .to_string();
    let initial_shape = overlay_shape(&mode, &row, &rows, &extra, &minimal_mode);
    let fetched = format!(
        "v{}",
        init.get("version").and_then(Value::as_u64).unwrap_or(0)
    );
    // A temporary sample must never take the real overlay's shortcut.
    if !preview {
        win::spawn_hotkey_listener(&args);
    }
    let preview_seconds = preview
        .then(|| {
            args.windows(2)
                .find(|w| w[0] == "--preview-seconds")
                .and_then(|pair| pair[1].parse::<u64>().ok())
        })
        .flatten();
    if let Some(seconds) = preview_seconds {
        // A diagnostic window never outlives its requested preview duration,
        // even if graphics initialisation fails before the GPUI event loop.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(seconds.clamp(1, 300)));
            std::process::exit(0);
        });
    }

    let url0 = url;
    gpui_platform::application().run(move |cx: &mut App| {
        #[cfg(windows)]
        if let Some(process) = server {
            // Check independently of HTTP so a pending request never delays shutdown.
            cx.spawn(async move |cx| {
                while process.running() {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let zoom = Layout::load().unwrap_or_default().zoom;
        let bounds = Bounds::centered(
            None,
            size(
                px((initial_shape.width + 2. * fx::BLEED) * zoom),
                px((initial_shape.height + 2. * fx::BLEED) * zoom),
            ),
            cx,
        );
        let opaque = std::env::var("GPUI_OVERLAY_OPAQUE").ok().as_deref() == Some("1");
        let opts = if opaque {
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some(WINDOW_TITLE.into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // Normal overlapped windows get WS_BORDER/WS_DLGFRAME from Windows, which exposes
                // a native rectangular outline over the transparent glow bleed. PopUp is borderless.
                kind: WindowKind::PopUp,
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            }
        } else {
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(WINDOW_TITLE.into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                // No empty or stale card flash while the loop applies the current visibility.
                show: !cfg!(windows),
                // Borderless tool window; a Normal window paints a second rectangular native frame
                // around the transparent bleed and rounded skin.
                kind: WindowKind::PopUp,
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(WindowDecorations::Client),
                focus: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            }
        };

        let result = cx.open_window(opts, move |window, cx| {
            window.set_rem_size(px(16. * zoom));
            cx.new(move |cx| {
                OverlayCard::new(
                    row.clone(),
                    url0.clone(),
                    fetched.clone(),
                    OverlayStartup {
                        mode: mode.clone(),
                        rows: rows.clone(),
                        extra: extra.clone(),
                        minimal: minimal_mode.clone(),
                    },
                    cx,
                )
            })
        });
        cx.spawn(async move |cx| {
            if let Err(error) = result.await {
                eprintln!("Cannot create overlay: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::{overlay_eligible, overlay_height, overlay_shape, popup, OverlayShape, Visibility};
    #[test]
    fn percentile_endpoints_fit_the_narrow_column() {
        for (n, expected) in [
            (100., "100%"),
            (99.99, "100%"),
            (44., "44.0%"),
            (0., "0.0%"),
        ] {
            assert_eq!(
                super::pct_text(&serde_json::json!({"height_pct":n}), "height_pct").as_deref(),
                Some(expected)
            );
        }
    }
    #[test]
    fn overlay_height_tracks_visible_content() {
        assert_eq!(overlay_height(true, true), 196.);
        assert_eq!(overlay_height(false, true), 216.);
        assert_eq!(overlay_height(false, false), 184.);
    }
    use serde_json::{json, Value};

    #[test]
    fn line_shape_covers_battles_and_wild_captures_and_suppresses_previous_strip() {
        use super::minimal::{line_width, LINE_HEIGHT};
        let battle =
            json!({"id":"battle","battle_kind":"dice","pet_state":"fighting","in_battle":true});
        let wild = json!({"id":"wild","battle_kind":"outside","outside_capture":true,"pet_state":"caught"});
        let extra = json!({"id":"previous-capture","capture_seq":1});
        let rows = [wild.clone()];
        let line_shape = |row: &Value| OverlayShape {
            width: line_width(row),
            height: LINE_HEIGHT,
        };
        assert_eq!(
            overlay_shape("standard", &battle, &[], &Value::Null, "line"),
            line_shape(&battle)
        );
        // The battle capture strip never expands the one-line summary.
        assert_eq!(
            overlay_shape("standard", &battle, &[], &extra, "line"),
            line_shape(&battle)
        );
        // All medals stay visible: each extra medal adds exactly its measured width.
        let many = json!({
            "id":"battle-many-medals","battle_kind":"dice","pet_state":"caught","species":"乐乐鲨",
            "medals":["a","b","c","d","e"],"medal_names":["A","B","C","D","E"]
        });
        let widened = overlay_shape("standard", &many, &[], &Value::Null, "line");
        assert_eq!(widened.height, LINE_HEIGHT);
        assert_eq!(widened.width, line_width(&many));
        assert!(widened.width >= line_width(&battle) + 100.);
        assert_eq!(
            overlay_shape("standard", &battle, &[], &extra, "off"),
            OverlayShape {
                width: board_style::placement::CARD_WIDTH,
                height: 216.
            }
        );
        // Both wild captures (single card and consecutive list) use one line.
        assert_eq!(
            overlay_shape("standard", &wild, &[], &Value::Null, "line"),
            line_shape(&wild)
        );
        assert_eq!(
            overlay_shape("list", &Value::Null, &rows, &Value::Null, "line"),
            line_shape(&wild)
        );
        // Standard card mode retains the two original wild presentations.
        for (setting, source_mode, row, items, height) in [
            ("off", "standard", &wild, &[][..], 184.),
            ("off", "list", &Value::Null, &rows[..], 196.),
            // The removed orb value cannot produce a circle or survive as a mode.
            ("orb", "standard", &battle, &[][..], 184.),
        ] {
            assert_eq!(
                overlay_shape(source_mode, row, items, &Value::Null, setting),
                OverlayShape {
                    width: board_style::placement::CARD_WIDTH,
                    height
                }
            );
        }
    }
    use std::time::{Duration, Instant};

    #[test]
    fn fresh_list_restores_expired_card_and_battle_always_replaces_list() {
        let start = Instant::now();
        let later = start + Duration::from_secs(2);
        let wild = json!({"id":"wild-1","popup_seq":1,"pet_state":"caught"});
        let battle = json!({"id":"battle-1","popup_seq":1,"in_battle":true});
        let mut v = Visibility {
            current: None,
            visible: false,
            dwell: Duration::from_secs(1),
            until: start,
        };
        v.update(start, popup(&wild, false, false), true, false, true, 1.);
        assert!(v.visible);
        v.update(later, popup(&wild, false, false), true, false, true, 1.);
        assert!(!v.visible);
        v.update(
            later,
            popup(&Value::Null, true, false),
            true,
            false,
            false,
            1.,
        );
        assert!(v.visible);
        v.update(
            later,
            popup(&Value::Null, true, false),
            true,
            true,
            false,
            1.,
        );
        v.update(
            later,
            popup(&Value::Null, true, false),
            true,
            false,
            false,
            1.,
        );
        assert!(!v.visible);
        v.update(later, popup(&battle, false, false), true, false, true, 1.);
        assert!(v.visible);
        assert_ne!(popup(&wild, false, false), popup(&battle, false, false));
    }

    #[test]
    fn manual_summon_respects_timeout_and_disabled_preference() {
        let start = Instant::now();
        let mut v = Visibility {
            current: None,
            visible: false,
            dwell: Duration::from_secs(1),
            until: start,
        };
        v.update(start, None, true, true, true, 1.);
        assert!(v.visible);
        v.update(start + Duration::from_secs(2), None, true, false, true, 1.);
        assert!(!v.visible);
        v.update(start, None, false, true, true, 1.);
        assert!(!v.visible);
    }

    #[test]
    fn named_medals_keep_overlay_eligible_without_image_files() {
        assert!(overlay_eligible(
            &json!({"pet_state":"ended","medals":[],"medal_names":["大块头"]})
        ));
        assert!(super::icon_path("../Cargo.toml").is_none());
    }
    #[test]
    fn predicted_shiny_is_not_labeled_as_confirmed() {
        let mut tag = json!({"key":"shiny","name":"异色","exact":false});
        assert_eq!(super::mutation_label(&tag), Some("疑似异色"));
        tag["exact"] = json!(true);
        assert_eq!(super::mutation_label(&tag), Some("异色"));
    }

    #[test]
    fn overlay_shows_active_battle_hides_any_exit_unless_captured_or_medal() {
        // Active battle: plain fighting and active reveal both stay visible.
        assert!(overlay_eligible(
            &json!({"pet_state":"fighting","in_battle":true,"medals":[],"mutation_tags":[]})
        ));
        assert!(overlay_eligible(
            &json!({"pet_state":"shield_broken","in_battle":true,"settled":false,"medals":[]})
        ));
        // Any exit hides uncaptured rows immediately, even when shield was broken or mutation predicted.
        assert!(!overlay_eligible(
            &json!({"pet_state":"ended","in_battle":false,"settled":true,"medals":[],"mutation_tags":[]})
        ));
        assert!(!overlay_eligible(
            &json!({"pet_state":"shield_broken","in_battle":false,"settled":true,"medals":[],"mutation_tags":[{"key":"shiny"}]})
        ));
        // Exceptions: captured pets and any exited row that earned a medal keep normal dwell.
        assert!(overlay_eligible(
            &json!({"pet_state":"caught","in_battle":false,"settled":true,"medals":[]})
        ));
        assert!(overlay_eligible(
            &json!({"pet_state":"ended","in_battle":false,"settled":true,"medals":["icons/medal/a.webp"],"mutation_tags":[]})
        ));
        assert!(overlay_eligible(
            &json!({"pet_state":"shield_broken","in_battle":false,"settled":true,"medals":["icons/medal/a.webp"]})
        ));
    }
}
