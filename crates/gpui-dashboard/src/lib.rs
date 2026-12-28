//! Native battle history, capture list and watch editor.
use gpui::{
    div, hsla, img, linear_color_stop, linear_gradient, point, prelude::*, px, rgb, size, App,
    Bounds, BoxShadow, ClipboardItem, Context, Entity, Render, TitlebarOptions,
    UniformListScrollHandle, Window, WindowBounds, WindowOptions,
};
use gpui::{Animation, AnimationExt};
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

const MUT_KEYS: [&str; 6] = [
    "shiny",
    "colorful",
    "shiny_colorful",
    "fantastic",
    "nightmare",
    "mixblood",
];
const C_MUTED: u32 = 0xa6b8cd;
const C_DIM: u32 = 0x8195b0;
const C_FG: u32 = 0xeaf3ff;
const C_GOLD: u32 = 0xffd483;
const C_RED: u32 = 0xf26b6b;
const C_BLUE: u32 = 0x66b7ff;
const C_PINK: u32 = 0xff8edb;

mod api;
mod board;
mod card;
mod compat;
mod controls;
mod detail_ui;
mod effects;
mod evolution;
mod input;
mod position_ui;
mod settings_ui;
mod shell;
mod type_colors;
mod updates;
mod watch_ui;
mod watch_view;
mod wild_page;
const MINT: u32 = 0x54e2c2;
const EDGE: u32 = 0x263750;
const PANEL: u32 = 0x141f32;
use api::{
    fetch_data, fetch_meta, fetch_token, load_saved_zoom, load_ui_prefs, post_control, post_json,
    save_ui_prefs, save_zoom, DashData, UiPrefs,
};
use input::WatchInput;

#[derive(Clone)]
struct StartupOptions {
    select_first: bool,
    select_id: Option<String>,
    zoom: f32,
    watch_editor_open: bool,
    sort_asc: bool,
    page: usize,
    scroll_item: Option<usize>,
    watch_nature_open: bool,
    watch_species_open: bool,
    settings_open: bool,
    wild_page_open: bool,
}

struct Dashboard {
    data: DashData,
    url: String,
    token: String,
    card_zoom: f32,
    control_msg: Option<String>,
    medal_filter: u8,
    size_filter: u8,
    voice_filter: u8,
    mut_filter: u16,
    nature_up_filter: u8,
    nature_down_filter: u8,
    perfect_filter: bool,
    selected: Option<String>,
    page: usize,
    sort_asc: bool,
    scroll: UniformListScrollHandle,
    watch_saving: bool,
    search: Entity<WatchInput>,
    query: String,
    name_search: Entity<WatchInput>,
    name_query: String,
    filters_open: bool,
    quick_filter: usize,
    compatibility: compat::Status,
    offline_mode: bool,
    refresh: bool,
    quitting: bool,
    loading: bool,
    index: Option<board::Index>,
    cards: HashMap<usize, Entity<card::CardBody>>,
    wild_cards: HashMap<usize, Entity<wild_page::RowBody>>,
    debug_scroll_item: Option<usize>,
    watch_page_open: bool,
    watch_active_group: usize,
    watch_groups: Vec<watch_ui::WatchGroupDraft>,
    settings_open: bool,
    wild_page_open: bool,
    wild_page: usize,
    wild_sort_asc: bool,
    page_size: usize,
    page_drag: Option<f32>,
    position: position_ui::Editor,
    hide_ended: bool,
    settings_inflight: bool,
    pending_settings: Option<Value>,
    num_inputs: HashMap<&'static str, Entity<WatchInput>>,
    num_synced: HashMap<&'static str, String>,
    fx_phase: f32,
    fx_active: bool,

    detail: Option<Value>,
    detail_loading: bool,
    detail_error: Option<String>,
    detail_raw_open: bool,
}

impl Dashboard {
    fn new(data: DashData, url: String, opts: StartupOptions, cx: &mut Context<Self>) -> Self {
        Self::start_updates(cx);
        let token = String::new();
        let search = cx.new(|cx| WatchInput::new("搜索精灵、性格、系别", cx));
        cx.observe(&search, |this, input, cx| {
            let query = input.read(cx).text().trim().to_lowercase();
            if this.query != query {
                this.query = query;
                this.reset_pages();
                cx.notify();
            }
        })
        .detach();
        let name_search = cx.new(|cx| WatchInput::new("名称，如：小翼龙", cx));
        cx.observe(&name_search, |this, input, cx| {
            let query = input.read(cx).text().trim().to_lowercase();
            if this.name_query != query {
                this.name_query = query;
                this.reset_pages();
                cx.notify();
            }
        })
        .detach();
        let selected = if let Some(id) = opts.select_id.clone() {
            Some(id)
        } else if opts.select_first {
            (if opts.wild_page_open {
                &data.wild
            } else {
                &data.rows
            })
            .first()
            .and_then(|r| r.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
        } else {
            None
        };
        let watch_groups = watch_ui::drafts_from_config(
            &data.watch,
            opts.watch_nature_open,
            opts.watch_species_open,
            cx,
        );
        let ui_prefs = load_ui_prefs();
        let mut num_inputs: HashMap<&'static str, Entity<WatchInput>> = HashMap::new();
        let mut num_synced: HashMap<&'static str, String> = HashMap::new();
        let owner = cx.weak_entity();
        for key in settings_ui::NUM_KEYS {
            let draft = settings_ui::draft_for(&data.settings, key);
            let initial = draft.clone();
            let input = cx.new(move |cx| WatchInput::with_text("", &initial, cx));
            let weak = owner.clone();
            input.update(cx, |input, _| input.set_submit_target(weak, key));
            num_inputs.insert(key, input);
            num_synced.insert(key, draft);
        }
        let position = position_ui::Editor::new(&mut num_inputs, cx);
        let mut dashboard = Self {
            data,
            url,
            token,
            card_zoom: opts.zoom.clamp(0.80, 1.30),
            control_msg: None,
            medal_filter: 0,
            size_filter: 0,
            voice_filter: 0,
            mut_filter: 0,
            nature_up_filter: 0,
            nature_down_filter: 0,
            perfect_filter: false,
            selected: None,
            page: opts.page,
            sort_asc: opts.sort_asc || ui_prefs.default_sort_asc,
            page_size: ui_prefs.page_size,
            page_drag: None,
            position,
            scroll: UniformListScrollHandle::default(),
            search,
            query: String::new(),
            name_search,
            name_query: String::new(),
            filters_open: std::env::args().any(|arg| arg == "--filters"),
            quick_filter: 0,
            compatibility: compat::Status::scan(),
            offline_mode: std::env::args().any(|a| a == "--offline"),
            refresh: false,
            quitting: false,
            loading: false,
            index: None,
            cards: HashMap::new(),
            wild_cards: HashMap::new(),
            watch_saving: false,
            debug_scroll_item: opts.scroll_item,
            watch_page_open: opts.watch_editor_open,
            watch_active_group: 0,
            watch_groups,
            settings_open: opts.settings_open,
            wild_page_open: opts.wild_page_open,
            wild_page: if opts.wild_page_open { opts.page } else { 0 },
            wild_sort_asc: opts.sort_asc || ui_prefs.default_sort_asc,
            hide_ended: ui_prefs.hide_ended,
            settings_inflight: false,
            pending_settings: None,
            num_inputs,
            num_synced,
            fx_phase: 0.0,
            fx_active: false,

            detail: None,
            detail_loading: false,
            detail_error: None,
            detail_raw_open: false,
        };
        if let Some(id) = selected {
            dashboard.open_detail(id, cx);
        }
        dashboard
    }
    fn persist_ui_prefs(&self) {
        save_ui_prefs(&UiPrefs {
            page_size: self.page_size,
            hide_ended: self.hide_ended,
            default_sort_asc: self.sort_asc,
        });
    }
    fn set_page(&mut self, page: usize) {
        self.page = page;
        self.close_detail();
        self.top();
    }
    fn close_detail(&mut self) {
        self.selected = None;
        self.detail = None;
        self.detail_loading = false;
        self.detail_error = None;
        self.detail_raw_open = false;
    }
    fn open_detail(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_deref() == Some(id.as_str()) {
            self.close_detail();
            cx.notify();
            return;
        }
        self.selected = Some(id.clone());
        self.detail = None;
        self.detail_loading = true;
        self.detail_error = None;
        self.detail_raw_open = false;
        let url = self.url.clone();
        let req_id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { api::fetch_battle(&url, &req_id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.selected.as_deref() == Some(id.as_str()) {
                    this.detail_loading = false;
                    match result {
                        Ok(v) => {
                            this.detail = Some(v);
                            this.detail_error = None;
                        }
                        Err(e) => {
                            this.detail = None;
                            this.detail_error = Some(e);
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn detail_layer(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let id = self.selected.as_deref()?;
        let row = self
            .data
            .rows
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(id))
            .or_else(|| {
                self.data
                    .wild
                    .iter()
                    .find(|r| r.get("id").and_then(Value::as_str) == Some(id))
            })?;
        let panel = detail_ui::detail_drawer(
            self.detail.as_ref(),
            row,
            self.detail_loading,
            self.detail_error.as_deref(),
            self.detail_raw_open,
            cx,
        );
        let panel = if b(&self.data.settings, "reduce_motion") {
            panel
        } else {
            div()
                .flex()
                .justify_end()
                .h_full()
                .max_w(gpui::relative(1.))
                .child(panel)
                .with_animation(
                    "drawer-arrive",
                    Animation::new(Duration::from_millis(200))
                        .with_easing(|p| 1. - (1. - p).powi(3)),
                    |d, p| {
                        d.relative()
                            .left(px((1. - p) * 26.))
                            .opacity(0.55 + 0.45 * p)
                    },
                )
                .into_any_element()
        };
        Some(
            div()
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .right(px(0.))
                .bottom(px(0.))
                .overflow_hidden()
                .flex()
                .flex_row()
                .justify_end()
                .child(
                    div()
                        .id("detail-mask")
                        .occlude()
                        .absolute()
                        .top(px(0.))
                        .left(px(0.))
                        .right(px(0.))
                        .bottom(px(0.))
                        .bg(hsla(0.60, 0.35, 0.025, 0.66))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_detail();
                            cx.notify();
                        })),
                )
                .child(panel)
                .into_any_element(),
        )
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("—").to_string()
}
fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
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
fn medal_names(v: &Value) -> Vec<String> {
    let names = str_list(v, "medal_names");
    if !names.is_empty() {
        return names;
    }
    v.get("medal_items")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}
fn hex_color(hex: &str) -> Option<u32> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        u32::from_str_radix(h, 16).ok()
    } else {
        None
    }
}

fn mode_of(v: &Value) -> &'static str {
    board_style::fx_mode(
        v["mutation_tags"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default(),
    )
}
use board_style::nick_color_for_mode as nick_color;
fn type_color(name: &str) -> u32 {
    type_colors::color_for_name(name)
}
fn visual_kind(v: &Value) -> &'static str {
    mode_of(v)
}
fn icons_root() -> PathBuf {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let primary = PathBuf::from("resources/icons");
        if primary.is_dir() || !std::path::Path::new("3-战斗看板/icons").is_dir() {
            primary
        } else {
            PathBuf::from("3-战斗看板/icons")
        }
    })
    .clone()
}
fn icon_path(rel: &str) -> PathBuf {
    let sub = rel.strip_prefix("icons/").unwrap_or(rel);
    if sub.contains(':')
        || std::path::Path::new(sub)
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return PathBuf::new();
    }
    icons_root().join(sub)
}
fn stat_icon(name: &str) -> Option<PathBuf> {
    static FILES: [std::sync::OnceLock<Option<PathBuf>>; 6] =
        [const { std::sync::OnceLock::new() }; 6];
    let slot = match name {
        "生命" => 0,
        "物攻" => 1,
        "物防" | "防御" => 2,
        "魔攻" => 3,
        "魔防" => 4,
        "速度" => 5,
        _ => return None,
    };
    FILES[slot]
        .get_or_init(|| {
            let path = icons_root()
                .join("filter")
                .join(format!("ui_pet_attribute_{:02}_png.webp", slot + 1));
            path.is_file().then_some(path)
        })
        .clone()
}
fn bonus_items(v: &Value) -> Vec<(String, Option<i64>)> {
    let vals = v.get("bonus_vals").and_then(Value::as_object);
    str_list(v, "bonus")
        .into_iter()
        .map(|nm| {
            let val = vals
                .and_then(|o| o.get(&nm))
                .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)));
            (nm, val)
        })
        .collect()
}
fn pct_text(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_f64)
        .map(|x| format!("{:.1}%", x))
}
fn highlights(v: &Value) -> (Option<u32>, Option<u32>) {
    board_style::measurement_colors(&medal_names(v))
}
fn page_window(current: usize, total: usize) -> Vec<Option<usize>> {
    if total <= 9 {
        return (0..total).map(Some).collect();
    }
    let start = current.saturating_sub(2).min(total - 5);
    let end = (start + 5).min(total);
    let mut out = Vec::new();
    if start > 0 {
        out.push(Some(0));
        if start > 1 {
            out.push(None);
        }
    }
    for i in start..end {
        out.push(Some(i));
    }
    if end < total {
        if end + 1 < total {
            out.push(None);
        }
        out.push(Some(total - 1));
    }
    out
}
fn hms_epoch(v: &Value, k: &str) -> String {
    let Some(x) = v.get(k).and_then(Value::as_f64) else {
        return "—".to_string();
    };
    let total = ((x as i64 + 8 * 3600).rem_euclid(86400)) as u32;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total % 3600) / 60,
        total % 60
    )
}
fn filters_pass(r: &Value, only_longqi: bool, medal: u8, size: u8, voice: u8, muts: u16) -> bool {
    if only_longqi && !b(r, "from_longqi") {
        return false;
    }
    if medal == 0 && size == 0 && voice == 0 && muts == 0 {
        return true;
    }
    let names = if medal | size | voice != 0 {
        medal_names(r)
    } else {
        Vec::new()
    };
    let has_medal = !names.is_empty()
        || r.get("medals")
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false);
    if medal == 1 && !has_medal {
        return false;
    }
    if medal == 2 && has_medal {
        return false;
    }
    if size != 0 {
        let ok = (size & 1 != 0 && names.iter().any(|x| x == "大块头"))
            || (size & 2 != 0 && names.iter().any(|x| x == "小不点"));
        if !ok {
            return false;
        }
    }
    if voice != 0 {
        let ok = (voice & 1 != 0 && names.iter().any(|x| x == "婉转声"))
            || (voice & 2 != 0 && names.iter().any(|x| x == "粗嗓门"));
        if !ok {
            return false;
        }
    }
    if muts != 0 {
        let Some(tag) = board_style::mutation::for_row(r) else {
            return muts & (1 << 6) != 0;
        };
        let kind = board_style::mutation::key(tag);
        return MUT_KEYS
            .iter()
            .position(|&k| k == kind)
            .is_some_and(|i| muts & (1 << i) != 0);
    }
    true
}

fn section_box<E: IntoElement>(title: &'static str, body: E) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_2p5()
        .rounded_lg()
        .bg(rgb(0x141f32))
        .border_1()
        .border_color(rgb(0x263750))
        .child(div().text_xs().text_color(rgb(C_DIM)).child(title))
        .child(body)
}

pub fn run() {
    let mut url =
        std::env::var("ROCO_BOARD_URL").unwrap_or_else(|_| "http://127.0.0.1:8787".into());
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|x| x == "--url") {
        if let Some(v) = args.get(i + 1) {
            url = v.clone();
        }
    }
    let select_first = args.iter().any(|x| x == "--select-first");
    let select_id = args
        .iter()
        .position(|x| x == "--select-id")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let watch_editor_open = args.iter().any(|x| x == "--watch-editor");
    let sort_asc = args.iter().any(|x| x == "--sort-asc");
    let watch_nature_open = args.iter().any(|x| x == "--watch-nature-open");
    let watch_species_open = args.iter().any(|x| x == "--watch-species-open");
    let settings_open = args.iter().any(|x| x == "--settings");
    let wild_page_open = args.iter().any(|x| x == "--wild-page");
    let initial_page = args
        .iter()
        .position(|x| x == "--page")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let scroll_item = args
        .iter()
        .position(|x| x == "--scroll-item")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<usize>().ok());
    let cli_zoom = args
        .iter()
        .position(|x| x == "--zoom")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|z| z.is_finite())
        .map(|z| z.clamp(0.80, 1.30));
    let initial_zoom = cli_zoom.or_else(load_saved_zoom).unwrap_or(1.0);
    let startup = StartupOptions {
        select_first,
        select_id,
        zoom: initial_zoom,
        watch_editor_open,
        sort_asc,
        page: initial_page,
        scroll_item,
        watch_nature_open,
        watch_species_open,
        settings_open,
        wild_page_open,
    };
    // A bounded sample is separate from the normal, live-backed preview flag.
    let preview = args
        .windows(2)
        .find(|pair| pair[0] == "--preview-seconds")
        .and_then(|pair| pair[1].parse::<u64>().ok());
    let first = if preview.is_some() {
        let Some(data) = api::preview_data() else {
            return;
        };
        url.clear();
        data
    } else if let Some(meta) = fetch_meta(&url) {
        fetch_data(&url, Some(&meta))
    } else {
        api::offline("未连接".into())
    };
    let url0 = url.clone();
    gpui_platform::application().run(move |cx: &mut App| {
        input::bind_keys(cx);
        if let Some(seconds) = preview {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(seconds.clamp(1, 120)))
                    .await;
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
        let area = cx
            .primary_display()
            .map(|d| d.visible_bounds().size)
            .unwrap_or(size(px(1360.), px(910.)));
        let size_hint = std::env::var("GPUI_DASHBOARD_PREVIEW_SIZE")
            .ok()
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some((
                    w.parse::<u16>().ok()?.max(800) as f32,
                    h.parse::<u16>().ok()?.max(560) as f32,
                ))
            })
            .unwrap_or((1280., 840.));
        let bounds = Bounds::centered(
            None,
            size(
                (area.width - px(34.)).min(px(size_hint.0)),
                (area.height - px(52.)).min(px(size_hint.1)),
            ),
            cx,
        );
        cx.open_window(
            WindowOptions {
                focus: preview.is_none(),
                window_min_size: Some(size(px(800.), px(560.))),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("洛克看板  ·  RocoBoard".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            move |_, cx| cx.new(move |cx| Dashboard::new(first, url0, startup, cx)),
        )
        .detach_and_log_err(cx);
        if preview.is_none() {
            cx.activate(true);
        }
    });
}
