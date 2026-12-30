//! Persistent dashboard/overlay/capture/history settings page.
use super::*;

pub(crate) const NUM_KEYS: [&str; 8] = [
    "overlay_auto_hide_secs",
    "capture_entry_secs",
    "capture_row_secs",
    "capture_exit_secs",
    "battle_previous_capture_gap_secs",
    "history_max_records",
    "history_retention_days",
    "history_max_value",
];
fn size_factor(unit: &str) -> f64 {
    match unit {
        "B" => 1.0,
        "KB" => 1024.0,
        _ => 1048576.0,
    }
}
fn compact_number(x: f64) -> String {
    let s = format!("{:.7}", x);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" {
        "0".into()
    } else {
        s.into()
    }
}
/// Initial / authoritative draft text shown in each editable numeric box.
pub(crate) fn draft_for(settings: &Value, key: &str) -> String {
    let f = |k: &str, d: f64| settings.get(k).and_then(Value::as_f64).unwrap_or(d);
    match key {
        "overlay_auto_hide_secs" => format!("{:.1}", f(key, 15.0)),
        "capture_entry_secs" => format!("{:.1}", f(key, 3.0)),
        "capture_row_secs" => format!("{:.1}", f(key, 8.0)),
        "capture_exit_secs" => format!("{:.1}", f(key, 8.0)),
        "battle_previous_capture_gap_secs" => format!("{:.1}", f(key, 10.0)),
        "history_retention_days" => format!("{:.1}", f(key, 7.0)),
        "history_max_records" => format!("{:.0}", f(key, 2000.0)),
        "history_max_value" => {
            let bytes = settings
                .get("history_max_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(100 * 1024 * 1024);
            let unit = settings
                .get("history_size_unit")
                .and_then(Value::as_str)
                .unwrap_or("MB");
            compact_number(bytes as f64 / size_factor(unit))
        }
        _ => String::new(),
    }
}

/// Pure parser for a manually typed setting value (also covered by unit tests).
pub(crate) fn manual_patch(
    settings: &Value,
    key: &'static str,
    raw: &str,
) -> Result<Value, String> {
    let cleaned = raw.trim().replace([',', '，'], "");
    if cleaned.is_empty() {
        return Err("请输入数值".into());
    }
    if key == "history_max_records" {
        return cleaned
            .parse::<u64>()
            .ok()
            .filter(|n| (10..=100_000).contains(n))
            .map(|n| serde_json::json!({ key: n }))
            .ok_or_else(|| "记录数须为 10 至 100000 的整数".into());
    }
    let val = cleaned
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| "请输入有效数字".to_string())?;
    if key == "history_max_value" {
        let unit = settings
            .get("history_size_unit")
            .and_then(Value::as_str)
            .unwrap_or("MB")
            .to_string();
        if !(1048576.0..=68719476736.0).contains(&(val * size_factor(&unit)).round()) {
            return Err("历史容量须在 1 MB 至 64 GB 之间".into());
        }
        Ok(serde_json::json!({ "history_max_value": val, "history_size_unit": unit }))
    } else {
        let (min, max) = match key {
            "overlay_auto_hide_secs" => (0.5, 300.0),
            "capture_entry_secs" => (0.1, 60.0),
            "capture_row_secs" => (0.5, 120.0),
            "capture_exit_secs" => (0.1, 120.0),
            "battle_previous_capture_gap_secs" => (0.1, 3600.0),
            "history_retention_days" => (0.1, 3650.0),
            _ => return Err("未知设置项".into()),
        };
        if !(min..=max).contains(&val) {
            return Err(format!("请输入 {min} 至 {max} 之间的数值"));
        }
        Ok(serde_json::json!({ key: val }))
    }
}

fn canonical_patch(mut patch: Value) -> Value {
    // One unit throughout the pending queue. Otherwise an earlier "+ 1 MB"
    // survives a later manual value because the server prioritizes bytes.
    if let Some(p) = patch.as_object_mut() {
        if let Some(v) = p.remove("history_max_value").and_then(|v| v.as_f64()) {
            let unit = p
                .get("history_size_unit")
                .and_then(Value::as_str)
                .unwrap_or("MB");
            p.insert(
                "history_max_bytes".into(),
                Value::from((v * size_factor(unit)).round() as u64),
            );
        }
    }
    patch
}

fn merge_patch(settings: &mut Value, patch: &Value) {
    if let Some(src) = patch.as_object() {
        if !settings.is_object() {
            *settings = serde_json::json!({});
        }
        for (k, v) in src {
            settings[k] = v.clone();
        }
    }
}

pub(super) fn option<F>(
    label: String,
    id: usize,
    active: bool,
    action: F,
    cx: &mut Context<Dashboard>,
) -> impl IntoElement
where
    F: Fn(&mut Dashboard, &mut Context<Dashboard>) + 'static,
{
    let apply = label == "应用";
    div()
        .id(("setting-opt", id))
        .px_2p5()
        .h(px(30.))
        .min_w(px(30.))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded_md()
        .text_size(px(13.))
        .whitespace_nowrap()
        .cursor_pointer()
        .bg(rgb(if active { 0x163e41 } else { 0x19273b }))
        .text_color(rgb(if active || apply { 0x70ebce } else { 0xb8cbe0 }))
        .border_1()
        .border_color(rgb(if active { 0x32776e } else { 0x2b3e57 }))
        .hover(|s| s.border_color(rgb(0x50c9b2)).text_color(rgb(0xeafffb)))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this, cx);
            cx.notify();
        }))
}
fn row(title: &'static str, controls: Vec<gpui::AnyElement>) -> impl IntoElement {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .py_2p5()
        .border_t_1()
        .border_color(rgb(0x25364c))
        .child(
            div()
                .text_size(px(13.))
                .text_color(rgb(0xd6e4f7))
                .child(title),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .justify_end()
                .gap_1p5()
                .children(controls),
        )
}
fn section(
    title: &'static str,
    note: &'static str,
    accent: u32,
    rows: Vec<gpui::AnyElement>,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_grow_1()
        .flex_basis(px(410.))
        .min_w(px(0.))
        .px_4()
        .pt_3()
        .pb_1()
        .rounded_xl()
        .bg(rgb(0x141f32))
        .border_1()
        .border_color(rgb(0x263750))
        .child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(rgb(accent)))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_size(px(16.))
                        .child(title),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(C_MUTED))
                .pt_1()
                .pb_3()
                .child(note),
        )
        .children(rows)
}
fn val_label(text: String) -> gpui::AnyElement {
    div()
        .w(px(82.))
        .text_center()
        .text_sm()
        .text_color(rgb(0x54e2c2))
        .child(text)
        .into_any_element()
}

impl Dashboard {
    /// Refresh drafts only when the setting changed on the server, or the draft still equals its last synced
    /// value. Unsaved typing in unrelated fields is preserved across stepper clicks and live data polls.
    pub(crate) fn sync_num_drafts(&mut self, cx: &mut Context<Self>) {
        let settings = self.data.settings.clone();
        for key in NUM_KEYS {
            let new_text = draft_for(&settings, key);
            let Some(input) = self.num_inputs.get(key).cloned() else {
                continue;
            };
            let last = self.num_synced.get(key).cloned().unwrap_or_default();
            let draft = input.read(cx).text();
            if (draft == last || new_text != last) && draft != new_text {
                let replacement = new_text.clone();
                input.update(cx, |input, cx| input.set_text_silent(&replacement, cx));
            }
            self.num_synced.insert(key, new_text);
        }
    }
    /// Validate and submit a manually typed numeric setting (Enter inside the field or the 应用 button).
    pub(crate) fn apply_manual_number(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if position_ui::KEYS.contains(&key) {
            self.apply_position(cx);
            return;
        }
        let Some(input) = self.num_inputs.get(key).cloned() else {
            return;
        };
        let raw = input.read(cx).text();
        match manual_patch(&self.data.settings, key, &raw) {
            Ok(patch) => {
                self.apply_settings(patch, cx);
                // Normalize an explicit submit even if rounding leaves the
                // server value unchanged. Other unfinished fields stay intact.
                let normalized = draft_for(&self.data.settings, key);
                if input.read(cx).text() != normalized {
                    input.update(cx, |input, cx| input.set_text_silent(&normalized, cx));
                }
            }
            Err(msg) => self.control_msg = Some(msg),
        }
        cx.notify();
    }
    pub(super) fn number_box(&self, key: &'static str, suffix: &str) -> gpui::AnyElement {
        let Some(input) = self.num_inputs.get(key).cloned() else {
            return val_label(format!("— {}", suffix));
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .w(px(if key == "history_max_value" {
                140.
            } else {
                100.
            }))
            .flex_shrink_0()
            .h(px(30.))
            .px_2()
            .rounded_md()
            .bg(rgb(0x0b1220))
            .border_1()
            .border_color(rgb(0x314760))
            .hover(|s| s.border_color(rgb(0x54e2c2)))
            .child(div().flex_1().min_w(px(0.)).child(input))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(C_MUTED))
                    .flex_shrink_0()
                    .child(suffix.to_string()),
            )
            .into_any_element()
    }

    fn reflect_settings(&mut self, settings: Value, cx: &mut Context<Self>) {
        self.data.overlay_enabled = settings
            .get("overlay_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(self.data.overlay_enabled);
        self.data.overlay_auto_hide_secs = settings
            .get("overlay_auto_hide_secs")
            .and_then(Value::as_f64)
            .unwrap_or(self.data.overlay_auto_hide_secs);
        self.data.settings = settings;
        self.sync_num_drafts(cx);
    }
    pub(super) fn apply_settings(&mut self, patch: Value, cx: &mut Context<Self>) {
        let patch = canonical_patch(patch);
        let mut original = self.data.settings.clone();
        if !original.is_object() {
            original = serde_json::json!({
                "overlay_enabled": self.data.overlay_enabled,
                "overlay_auto_hide_secs": self.data.overlay_auto_hide_secs,
            });
        }
        let mut draft = original.clone();
        merge_patch(&mut draft, &patch);
        self.reflect_settings(draft, cx);
        self.control_msg = Some("正在保存…".into());
        cx.notify();
        if self.settings_inflight {
            merge_patch(self.pending_settings.get_or_insert(Value::Null), &patch);
            return;
        }
        self.settings_inflight = true;
        self.start_settings_send(patch, original, cx);
    }

    fn start_settings_send(&mut self, patch: Value, original: Value, cx: &mut Context<Self>) {
        let url = self.url.clone();
        let token = self.token.clone();
        cx.spawn(async move |this, cx| {
            let (result, new_token) = cx
                .background_executor()
                .spawn(async move {
                    let mut res = post_json(&url, &token, "/api/settings", &patch);
                    let mut new_token = String::new();
                    if res.is_err() {
                        let tok = fetch_token(&url);
                        if !tok.is_empty() {
                            new_token = tok.clone();
                            res = post_json(&url, &tok, "/api/settings", &patch);
                        }
                    }
                    (res, new_token)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !new_token.is_empty() {
                    this.token = new_token;
                }
                match result {
                    Ok(v) if v["settings"].is_object() => {
                        // The POST already carries the cleaned settings. Let normal
                        // version polling refresh the rest of the board.
                        let saved = v["settings"].clone();
                        if let Some(next) = this.pending_settings.take() {
                            let mut draft = saved.clone();
                            merge_patch(&mut draft, &next);
                            this.reflect_settings(draft, cx);
                            this.start_settings_send(next, saved, cx);
                        } else {
                            this.reflect_settings(saved, cx);
                            this.settings_inflight = false;
                            this.control_msg = Some("设置已保存".into());
                        }
                    }
                    other => {
                        this.pending_settings = None;
                        this.settings_inflight = false;
                        this.reflect_settings(original, cx);
                        let reason = other.err().unwrap_or_else(|| "服务响应不完整".into());
                        this.control_msg = Some(format!("设置保存失败 · {reason}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    #[allow(clippy::too_many_arguments)]
    fn num_controls(
        &self,
        key: &'static str,
        val: f64,
        step: f64,
        min: f64,
        max: f64,
        id: usize,
        unit: &'static str,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let dec = move |this: &mut Dashboard, cx: &mut Context<Dashboard>| {
            let cur = this
                .data
                .settings
                .get(key)
                .and_then(Value::as_f64)
                .unwrap_or(val);
            let n = ((cur - step).clamp(min, max) * 10.0).round() / 10.0;
            this.apply_settings(serde_json::json!({key: n}), cx);
            cx.notify();
        };
        let inc = move |this: &mut Dashboard, cx: &mut Context<Dashboard>| {
            let cur = this
                .data
                .settings
                .get(key)
                .and_then(Value::as_f64)
                .unwrap_or(val);
            let n = ((cur + step).clamp(min, max) * 10.0).round() / 10.0;
            this.apply_settings(serde_json::json!({key: n}), cx);
            cx.notify();
        };
        vec![
            option("−".into(), id, false, dec, cx).into_any_element(),
            self.number_box(key, unit),
            option("+".into(), id + 1, false, inc, cx).into_any_element(),
            option(
                "应用".into(),
                id + 2,
                false,
                move |this, cx| {
                    this.apply_manual_number(key, cx);
                },
                cx,
            )
            .into_any_element(),
        ]
    }
    pub(super) fn settings_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.data.settings.clone();
        let num = |k: &str, default: f64| s.get(k).and_then(Value::as_f64).unwrap_or(default);
        let enabled = self.data.overlay_enabled;
        let minimal_mode = s
            .get("overlay_minimal_mode")
            .and_then(Value::as_str)
            .unwrap_or("off")
            .to_string();
        let capture_on = s
            .get("capture_outside_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let previous_capture_row = s
            .get("battle_previous_capture_row")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let hide_secs = num("overlay_auto_hide_secs", 15.0);
        let entry = num("capture_entry_secs", 3.0);
        let row_secs = num("capture_row_secs", 8.0);
        let exit_secs = num("capture_exit_secs", 8.0);
        let previous_gap = num("battle_previous_capture_gap_secs", 10.0);
        let max_bytes = s
            .get("history_max_bytes")
            .and_then(Value::as_u64)
            .unwrap_or(100 * 1024 * 1024);
        let max_records = s
            .get("history_max_records")
            .and_then(Value::as_u64)
            .unwrap_or(2000);
        let days = num("history_retention_days", 7.0);
        let unit = s
            .get("history_size_unit")
            .and_then(Value::as_str)
            .unwrap_or("MB")
            .to_string();

        let reduce = b(&self.data.settings, "reduce_motion");
        let motion_opts = vec![controls::toggle(
            "motion",
            "",
            !reduce,
            reduce,
            |d, cx| {
                d.apply_settings(
                    serde_json::json!({"reduce_motion":!b(&d.data.settings,"reduce_motion")}),
                    cx,
                )
            },
            cx,
        )];
        let size_opts = vec![self.page_size_slider(cx)];
        let sort_opts = vec![
            option(
                "最新在前".into(),
                3100,
                !self.sort_asc,
                |this, cx| {
                    this.sort_asc = false;
                    this.wild_sort_asc = false;
                    this.wild_page = 0;
                    this.persist_ui_prefs();
                    this.set_page(0);
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
            option(
                "最早在前".into(),
                3101,
                self.sort_asc,
                |this, cx| {
                    this.sort_asc = true;
                    this.wild_sort_asc = true;
                    this.wild_page = 0;
                    this.persist_ui_prefs();
                    this.set_page(0);
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
        ];
        let ended_opts = vec![controls::toggle(
            "ended",
            "",
            !self.hide_ended,
            reduce,
            |d, _| {
                d.hide_ended = !d.hide_ended;
                d.set_page(0);
                d.persist_ui_prefs();
            },
            cx,
        )];
        let zoom = self.card_zoom;
        let zoom_opts = vec![
            option(
                "−".into(),
                3300,
                false,
                |this, cx| {
                    this.card_zoom = ((this.card_zoom - 0.10).max(0.80) * 100.0).round() / 100.0;
                    save_zoom(this.card_zoom);
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
            val_label(format!("{:.0}%", zoom * 100.0)),
            option(
                "+".into(),
                3301,
                false,
                |this, cx| {
                    this.card_zoom = ((this.card_zoom + 0.10).min(1.30) * 100.0).round() / 100.0;
                    save_zoom(this.card_zoom);
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
            option(
                "重置".into(),
                3302,
                false,
                |this, cx| {
                    this.card_zoom = 1.0;
                    save_zoom(1.0);
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
        ];
        let overlay_opts = vec![controls::toggle(
            "overlay-setting",
            "",
            enabled,
            reduce,
            |d, cx| {
                d.apply_settings(
                    serde_json::json!({"overlay_enabled":!d.data.overlay_enabled}),
                    cx,
                )
            },
            cx,
        )];
        let minimal_opts = vec![
            option(
                "标准卡片".into(),
                3710,
                minimal_mode == "off",
                |d, cx| d.apply_settings(serde_json::json!({"overlay_minimal_mode":"off"}), cx),
                cx,
            )
            .into_any_element(),
            option(
                "一行摘要".into(),
                3711,
                minimal_mode == "line",
                |d, cx| d.apply_settings(serde_json::json!({"overlay_minimal_mode":"line"}), cx),
                cx,
            )
            .into_any_element(),
        ];
        let capture_opts = vec![controls::toggle(
            "wild-setting",
            "",
            capture_on,
            reduce,
            move |d, cx| {
                d.apply_settings(
                    serde_json::json!({"capture_outside_enabled":!capture_on}),
                    cx,
                )
            },
            cx,
        )];
        let previous_row_opts = vec![controls::toggle(
            "previous-setting",
            "",
            previous_capture_row,
            reduce,
            move |d, cx| {
                d.apply_settings(
                    serde_json::json!({"battle_previous_capture_row":!previous_capture_row}),
                    cx,
                )
            },
            cx,
        )];
        let unit_opts = ["B", "KB", "MB"]
            .into_iter()
            .enumerate()
            .map(|(i, u)| {
                option(
                    u.into(),
                    3501 + i,
                    unit == u,
                    move |this, cx| {
                        this.apply_settings(serde_json::json!({"history_size_unit": u}), cx);
                    },
                    cx,
                )
                .into_any_element()
            })
            .collect();
        let unit_step: u64 = match unit.as_str() {
            "B" => 1024,
            "KB" => 64 * 1024,
            _ => 1024 * 1024,
        };
        let bytes_now = max_bytes;
        let unit_dec = unit.clone();
        let unit_inc = unit.clone();
        let bytes_controls = vec![
            option(
                "−".into(),
                3600,
                false,
                move |this, cx| {
                    let cur = this
                        .data
                        .settings
                        .get("history_max_bytes")
                        .and_then(Value::as_u64)
                        .unwrap_or(bytes_now);
                    let n = cur.saturating_sub(unit_step).max(1024 * 1024);
                    this.apply_settings(
                        serde_json::json!({"history_max_bytes": n, "history_size_unit": unit_dec}),
                        cx,
                    );
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
            self.number_box("history_max_value", &unit),
            option(
                "+".into(),
                3601,
                false,
                move |this, cx| {
                    let cur = this
                        .data
                        .settings
                        .get("history_max_bytes")
                        .and_then(Value::as_u64)
                        .unwrap_or(bytes_now);
                    let n = cur.saturating_add(unit_step).min(64 * 1024 * 1024 * 1024);
                    this.apply_settings(
                        serde_json::json!({"history_max_bytes": n, "history_size_unit": unit_inc}),
                        cx,
                    );
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
            option(
                "应用".into(),
                3602,
                false,
                |this, cx| {
                    this.apply_manual_number("history_max_value", cx);
                },
                cx,
            )
            .into_any_element(),
        ];
        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .text_color(rgb(C_FG))
            .font_family("Microsoft YaHei UI")
            .p_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(self.position_panel(cx))
                    .child(section(
                        "看板显示",
                        "排序与每页数量同时用于战斗和战外记录",
                        0x54e2c2,
                        vec![
                            row("每页卡片数", size_opts).into_any_element(),
                            row("默认排序", sort_opts).into_any_element(),
                            row("显示已结束记录", ended_opts).into_any_element(),
                            row("卡片缩放", zoom_opts).into_any_element(),
                            row("看板与悬浮窗动效", motion_opts).into_any_element(),
                        ],
                    ))
                    .child(section(
                        "悬浮窗",
                        "一行摘要同时支持战斗与战外捕捉；连捕合并显示最新一条",
                        0x78b9ff,
                        vec![
                            row("显示悬浮窗", overlay_opts).into_any_element(),
                            row("显示模式", minimal_opts).into_any_element(),
                            row(
                                "自动隐藏",
                                self.num_controls(
                                    "overlay_auto_hide_secs",
                                    hide_secs,
                                    0.1,
                                    0.5,
                                    300.0,
                                    3700,
                                    "秒",
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            row("显示上场捕捉", previous_row_opts).into_any_element(),
                            row(
                                "两场最大间隔",
                                self.num_controls(
                                    "battle_previous_capture_gap_secs",
                                    previous_gap,
                                    0.1,
                                    0.1,
                                    3600.0,
                                    3760,
                                    "秒",
                                    cx,
                                ),
                            )
                            .into_any_element(),
                        ],
                    ))
                    .child(section(
                        "战外捕捉",
                        "连续捕捉时切换为极简列表，最多显示 6 行",
                        0xb8a3fd,
                        vec![
                            row("记录战外捕捉", capture_opts).into_any_element(),
                            row(
                                "连捕判定间隔",
                                self.num_controls(
                                    "capture_entry_secs",
                                    entry,
                                    0.1,
                                    0.1,
                                    60.0,
                                    3710,
                                    "秒",
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            row(
                                "每行停留时间",
                                self.num_controls(
                                    "capture_row_secs",
                                    row_secs,
                                    0.1,
                                    0.5,
                                    120.0,
                                    3720,
                                    "秒",
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            row(
                                "无新捕捉时退出",
                                self.num_controls(
                                    "capture_exit_secs",
                                    exit_secs,
                                    0.1,
                                    0.1,
                                    120.0,
                                    3730,
                                    "秒",
                                    cx,
                                ),
                            )
                            .into_any_element(),
                        ],
                    ))
                    .child(section(
                        "历史保留",
                        "超出限制时自动清理，过期记录会优先移除",
                        0xffd483,
                        vec![
                            row("容量单位", unit_opts).into_any_element(),
                            row("容量上限", bytes_controls).into_any_element(),
                            row(
                                "最大记录数",
                                self.num_controls_u64(
                                    "history_max_records",
                                    max_records,
                                    100,
                                    10,
                                    100000,
                                    3740,
                                    "条",
                                    cx,
                                ),
                            )
                            .into_any_element(),
                            row(
                                "保留天数",
                                self.num_controls(
                                    "history_retention_days",
                                    days,
                                    0.1,
                                    0.1,
                                    3650.0,
                                    3750,
                                    "天",
                                    cx,
                                ),
                            )
                            .into_any_element(),
                        ],
                    )),
            )
            .child(
                div()
                    .pt_3()
                    .text_sm()
                    .text_color(rgb(if self.compatibility.review {
                        C_GOLD
                    } else {
                        C_MUTED
                    }))
                    .child(self.compatibility.note()),
            )
            .child(
                div()
                    .pt_3()
                    .text_xs()
                    .text_color(rgb(C_MUTED))
                    .child("选项与加减按钮即时保存。直接输入数字后，按 Enter 或点击「应用」。"),
            )
    }
    #[allow(clippy::too_many_arguments)]
    fn num_controls_u64(
        &self,
        key: &'static str,
        val: u64,
        step: u64,
        min: u64,
        max: u64,
        id: usize,
        unit: &'static str,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let dec = move |this: &mut Dashboard, cx: &mut Context<Dashboard>| {
            let cur = this
                .data
                .settings
                .get(key)
                .and_then(Value::as_u64)
                .unwrap_or(val);
            let n = cur.saturating_sub(step).clamp(min, max);
            this.apply_settings(serde_json::json!({key: n}), cx);
            cx.notify();
        };
        let inc = move |this: &mut Dashboard, cx: &mut Context<Dashboard>| {
            let cur = this
                .data
                .settings
                .get(key)
                .and_then(Value::as_u64)
                .unwrap_or(val);
            let n = cur.saturating_add(step).min(max);
            this.apply_settings(serde_json::json!({key: n}), cx);
            cx.notify();
        };
        vec![
            option("−".into(), id, false, dec, cx).into_any_element(),
            self.number_box(key, unit),
            option("+".into(), id + 1, false, inc, cx).into_any_element(),
            option(
                "应用".into(),
                id + 2,
                false,
                move |this, cx| {
                    this.apply_manual_number(key, cx);
                },
                cx,
            )
            .into_any_element(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_out_of_range_values_and_merge_pending_sizes_in_bytes() {
        let s = serde_json::json!({"history_size_unit":"MB"});
        assert!(manual_patch(&s, "history_max_value", "0.5").is_err());
        assert!(manual_patch(&s, "capture_entry_secs", "10000").is_err());
        assert!(manual_patch(&s, "history_max_records", "0").is_err());
        let mut pending = serde_json::json!({"history_max_bytes": 1048576});
        merge_patch(
            &mut pending,
            &canonical_patch(manual_patch(&s, "history_max_value", "23.5").unwrap()),
        );
        assert_eq!(pending["history_max_bytes"], 24641536);
        assert!(pending.get("history_max_value").is_none());
    }
    #[test]
    fn manual_numeric_drafts_and_patches_support_decimals_large_records_and_units() {
        let s = serde_json::json!({"overlay_auto_hide_secs":20.0,"capture_entry_secs":3.0,"history_max_bytes":104857600,"history_max_records":2000,"history_size_unit":"MB","history_retention_days":7.0});
        for key in NUM_KEYS {
            assert!(!draft_for(&s, key).is_empty(), "draft for {key}");
        }
        assert_eq!(draft_for(&s, "overlay_auto_hide_secs"), "20.0");
        assert_eq!(draft_for(&s, "history_max_records"), "2000");
        assert_eq!(draft_for(&s, "history_max_value"), "100");
        assert_eq!(
            manual_patch(&s, "overlay_auto_hide_secs", " 12.34 ").unwrap()
                ["overlay_auto_hide_secs"],
            serde_json::json!(12.34)
        );
        assert_eq!(
            manual_patch(&s, "capture_entry_secs", "2.5").unwrap()["capture_entry_secs"],
            serde_json::json!(2.5)
        );
        assert_eq!(
            manual_patch(&s, "history_max_records", "50,000").unwrap()["history_max_records"],
            serde_json::json!(50000)
        );
        assert_eq!(
            manual_patch(&s, "history_retention_days", "7.5").unwrap()["history_retention_days"],
            serde_json::json!(7.5)
        );
        let p = manual_patch(&s, "history_max_value", "2048.5").unwrap();
        assert_eq!(p["history_max_value"], serde_json::json!(2048.5));
        assert_eq!(p["history_size_unit"], "MB");
        assert!(manual_patch(&s, "overlay_auto_hide_secs", "").is_err());
        assert!(manual_patch(&s, "overlay_auto_hide_secs", "abc").is_err());
        assert!(manual_patch(&s, "overlay_auto_hide_secs", "NaN").is_err());
        assert!(manual_patch(&s, "history_max_records", "-1").is_err());
        assert!(manual_patch(&s, "history_max_records", "12.5").is_err());
    }
}
