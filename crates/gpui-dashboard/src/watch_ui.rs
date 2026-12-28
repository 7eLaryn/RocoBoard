//! Independent watch groups with bonus icons and directional nature labels.
use super::*;

/// User-selected order: 物攻 → 魔攻 → 生命 → 速度 → 物防 → 魔防.
const STAT_OPTIONS: [&str; 6] = ["物攻", "魔攻", "生命", "速度", "物防", "魔防"];
const MEDAL_OPTIONS: [&str; 5] = ["大块头", "小不点", "婉转声", "粗嗓门", "完美无瑕"];
/// name, positive stat, negative stat — from nature.json + nature_effect.json.
const NATURE_TABLE: [(&str, &str, &str); 30] = [
    ("大胆", "物攻", "物防"),
    ("固执", "物攻", "魔攻"),
    ("调皮", "物攻", "魔防"),
    ("勇敢", "物攻", "速度"),
    ("逞强", "物攻", "生命"),
    ("稳重", "物防", "物攻"),
    ("天真", "物防", "魔攻"),
    ("懒散", "物防", "魔防"),
    ("悠闲", "物防", "速度"),
    ("坦率", "物防", "生命"),
    ("聪明", "魔攻", "物攻"),
    ("专注", "魔攻", "物防"),
    ("偏执", "魔攻", "魔防"),
    ("冷静", "魔攻", "速度"),
    ("理性", "魔攻", "生命"),
    ("警惕", "魔防", "物攻"),
    ("温顺", "魔防", "物防"),
    ("害羞", "魔防", "魔攻"),
    ("慎重", "魔防", "速度"),
    ("焦虑", "魔防", "生命"),
    ("胆小", "速度", "物攻"),
    ("急躁", "速度", "物防"),
    ("开朗", "速度", "魔攻"),
    ("莽撞", "速度", "魔防"),
    ("热情", "速度", "生命"),
    ("沉默", "生命", "物攻"),
    ("忧郁", "生命", "物防"),
    ("平和", "生命", "魔攻"),
    ("粗心", "生命", "魔防"),
    ("踏实", "生命", "速度"),
];

fn only_supported_medals(items: Vec<String>) -> Vec<String> {
    items
        .into_iter()
        .filter(|m| MEDAL_OPTIONS.contains(&m.as_str()))
        .collect()
}
fn matching_natures(
    up: &[String],
    down: &[String],
) -> Vec<(&'static str, &'static str, &'static str)> {
    NATURE_TABLE
        .iter()
        .copied()
        .filter(|(_, p, n)| {
            (up.is_empty() || up.iter().any(|x| x == p))
                && (down.is_empty() || down.iter().any(|x| x == n))
        })
        .collect()
}
fn load_group_natures(rule: &Value) -> Vec<String> {
    // Keep constraint-only groups without exact nature names as constraints.
    str_list(rule, "natures")
        .into_iter()
        .filter(|n| NATURE_TABLE.iter().any(|(name, _, _)| name == n))
        .collect()
}
fn toggle(list: &mut Vec<String>, name: &str) {
    if let Some(pos) = list.iter().position(|x| x == name) {
        list.remove(pos);
    } else {
        list.push(name.to_string());
    }
}

pub(super) struct WatchGroupDraft {
    /// Search-query input; selected targets are kept explicitly so several evolution forms can be checked together.
    species_input: Entity<WatchInput>,
    species: Vec<String>,
    bonuses: Vec<String>,
    nature_up: Vec<String>,
    nature_down: Vec<String>,
    natures: Vec<String>,
    medals: Vec<String>,
    nature_first: bool,
    species_dropdown_open: bool,
    nature_panel_open: bool,
}

impl WatchGroupDraft {
    fn from_rule(
        rule: &Value,
        nature_open: bool,
        species_open: bool,
        cx: &mut Context<Dashboard>,
    ) -> Self {
        let mut species = str_list(rule, "species_choices");
        if species.is_empty() {
            let primary = rule
                .get("species")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if !primary.is_empty() {
                species.push(primary);
            }
        }
        let input = cx.new(|cx| WatchInput::new("输入精灵名称，或展开已捕捉列表", cx));
        // Input is an independent GPUI entity. Its redraw alone will not
        // refresh the result list or the summary on the surrounding page.
        let mut previous = String::new();
        cx.observe(&input, move |this, input, cx| {
            let query = input.read(cx).text();
            if query == previous {
                return;
            }
            previous = query;
            if let Some(draft) = this
                .watch_groups
                .iter_mut()
                .find(|g| g.species_input == input)
            {
                draft.species_dropdown_open = !previous.trim().is_empty();
                cx.notify();
            }
        })
        .detach();
        Self {
            species_input: input,
            species,
            bonuses: str_list(rule, "bonuses"),
            nature_up: str_list(rule, "nature_up"),
            nature_down: str_list(rule, "nature_down"),
            natures: load_group_natures(rule),
            medals: only_supported_medals(str_list(rule, "medals")),
            nature_first: rule
                .get("nature_first")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            species_dropdown_open: species_open,
            nature_panel_open: nature_open,
        }
    }
    fn blank(nature_open: bool, cx: &mut Context<Dashboard>) -> Self {
        Self::from_rule(&Value::Null, nature_open, false, cx)
    }
    fn to_json(&self, cx: &App) -> Value {
        let typed = self.species_input.read(cx).text().trim().to_string();
        let mut choices = self.species.clone();
        if choices.is_empty() && !typed.is_empty() {
            choices.push(typed);
        }
        let species = choices.first().cloned().unwrap_or_default();
        let (natures, nature_up, nature_down) = if self.natures.is_empty() {
            (Vec::new(), self.nature_up.clone(), self.nature_down.clone())
        } else {
            (self.natures.clone(), Vec::new(), Vec::new())
        };
        serde_json::json!({
            "enabled": true,
            "species": species,
            "species_choices": choices,
            "bonuses": self.bonuses,
            "natures": natures,
            "nature_up": nature_up,
            "nature_down": nature_down,
            "medals": self.medals,
            "nature_first": self.nature_first,
        })
    }
}

pub(super) fn drafts_from_config(
    watch: &Value,
    nature_open: bool,
    species_open: bool,
    cx: &mut Context<Dashboard>,
) -> Vec<WatchGroupDraft> {
    let mut out = Vec::new();
    if let Some(groups) = watch.get("groups").and_then(Value::as_array) {
        for g in groups {
            out.push(WatchGroupDraft::from_rule(g, nature_open, species_open, cx));
        }
    }
    if out.is_empty() {
        out.push(WatchGroupDraft::from_rule(
            &Value::Null,
            nature_open,
            species_open,
            cx,
        ));
    }
    out
}

fn watch_chip<F>(
    label: String,
    id: usize,
    active: bool,
    on_pick: F,
    cx: &mut Context<Dashboard>,
) -> impl IntoElement
where
    F: Fn(&mut Dashboard) + 'static,
{
    div()
        .id(("watch-chip", id))
        .px_2()
        .py_1()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .bg(rgb(if active { 0x153c40 } else { 0x19273b }))
        .text_color(rgb(if active { 0x78efd6 } else { 0xb4c5dc }))
        .border_1()
        .border_color(rgb(if active { 0x34857a } else { 0x2a3b55 }))
        .hover(|s| s.border_color(rgb(0x54e2c2)).text_color(rgb(0xe1fffa)))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            on_pick(this);
            cx.notify();
        }))
}

fn stat_chip<F>(
    stat: &'static str,
    id: usize,
    active: bool,
    nature_up: Option<bool>,
    on_pick: F,
    cx: &mut Context<Dashboard>,
) -> impl IntoElement
where
    F: Fn(&mut Dashboard) + 'static,
{
    let (width, height, content) = if let Some(up) = nature_up {
        let label = watch_view::nature_term(stat, up)
            .text_size(px(14.))
            .font_weight(board_style::match_weight(gpui::FontWeight::MEDIUM, active));
        (62., 34., label.into_any_element())
    } else {
        let icon = stat_icon(stat)
            .map(|ic| img(ic).size(px(27.)).into_any_element())
            .unwrap_or_else(|| {
                div()
                    .text_size(px(12.))
                    .text_color(rgb(if active { 0x82f2d5 } else { C_FG }))
                    .child(stat)
                    .into_any_element()
            });
        (42., 42., icon)
    };
    let (selected_bg, accent) = match nature_up {
        Some(true) => (0x153a35, board_style::NATURE_UP),
        Some(false) => (0x3d2531, board_style::NATURE_DOWN),
        None => (0x174543, 0x51cbb1),
    };
    div()
        .id(("watch-chip", id))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .w(px(width))
        .h(px(height))
        .rounded_lg()
        .cursor_pointer()
        .bg(rgb(if active { selected_bg } else { 0x19273b }))
        .border_1()
        .border_color(rgb(if active { accent } else { 0x2a3b55 }))
        .hover(move |s| s.border_color(rgb(accent)))
        .child(content)
        .on_click(cx.listener(move |this, _, _, cx| {
            on_pick(this);
            cx.notify();
        }))
}

fn editor_button<F>(
    label: &'static str,
    id: usize,
    primary: bool,
    action: F,
    cx: &mut Context<Dashboard>,
) -> impl IntoElement
where
    F: Fn(&mut Dashboard, &mut Context<Dashboard>) + 'static,
{
    div()
        .id(("watch-btn", id))
        .px_3()
        .py_2()
        .rounded_lg()
        .text_sm()
        .cursor_pointer()
        .flex_shrink_0()
        .whitespace_nowrap()
        .bg(rgb(if primary { 0x54e2c2 } else { 0x19273b }))
        .text_color(rgb(if primary { 0x092928 } else { 0xc3d3e6 }))
        .border_1()
        .border_color(rgb(if primary { 0x54e2c2 } else { 0x30435c }))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .hover(move |s| s.bg(rgb(if primary { 0x7af3d8 } else { 0x263a54 })))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this, cx);
            cx.notify();
        }))
}

fn rule_section(
    title: &'static str,
    hint: &'static str,
    body: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(rgb(0x141f32))
        .border_1()
        .border_color(rgb(0x263750))
        .child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(C_FG))
                        .child(title),
                )
                .child(div().text_xs().text_color(rgb(C_MUTED)).child(hint)),
        )
        .child(body)
}

impl Dashboard {
    fn captured_species(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for r in self.data.rows.iter().chain(&self.data.wild) {
            let kind = r.get("event_kind").and_then(Value::as_str).unwrap_or("");
            if !(b(r, "caught")
                || b(r, "outside_capture")
                || kind == "pet_acquired"
                || kind == "pet_changed")
            {
                continue;
            }
            let name = s(r, "species");
            if !name.is_empty() && name != "—" && seen.insert(name.clone()) {
                out.push(name);
            }
        }
        out
    }

    pub(super) fn watch_matches_saved(&self, cx: &App) -> bool {
        let current: Vec<_> = self
            .watch_groups
            .iter()
            .map(|g| g.to_json(cx))
            .filter(|g| g["species"].as_str().is_some_and(|s| !s.is_empty()))
            .collect();
        self.data.watch["groups"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            == current.as_slice()
    }
    pub(super) fn open_watch_page(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // Preserve unsaved edits when moving between sidebar destinations.
        self.watch_page_open = true;
        self.close_detail();
        cx.notify();
    }

    /// Save a snapshot off the UI thread. Keep newer edits or a failed draft intact.
    fn submit_watch(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.watch_saving {
            return;
        }
        let snapshot: Vec<Value> = self.watch_groups.iter().map(|g| g.to_json(cx)).collect();
        let groups = snapshot
            .iter()
            .filter(|v| !v["species"].as_str().unwrap_or("").is_empty())
            .collect::<Vec<_>>();
        if enabled && groups.is_empty() {
            self.control_msg = Some("请先选择或输入目标精灵".into());
            cx.notify();
            return;
        }
        if groups.iter().any(|g| {
            g["species"]
                .as_str()
                .is_some_and(|s| s.chars().count() > 24)
        }) {
            self.control_msg = Some("精灵名称最多 24 个字".into());
            cx.notify();
            return;
        }
        let body = serde_json::json!({"enabled": enabled, "groups": groups});
        self.watch_saving = true;
        self.control_msg = Some("正在保存锁定提醒…".into());
        let token = self.token.clone();
        let url = self.url.clone();
        cx.spawn(async move |this, cx| {
            let (result, updated_token) = cx
                .background_executor()
                .spawn(async move {
                    let mut result = post_json(&url, &token, "/api/watch", &body);
                    let mut updated_token = None;
                    if result.is_err() {
                        let retry = fetch_token(&url);
                        if !retry.is_empty() {
                            result = post_json(&url, &retry, "/api/watch", &body);
                            updated_token = Some(retry);
                        }
                    }
                    (result, updated_token)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.watch_saving = false;
                if let Some(token) = updated_token {
                    this.token = token;
                }
                match result {
                    Ok(v) if v["watch"].is_object() => {
                        this.data.watch = v["watch"].clone();
                        let unchanged =
                            this.watch_groups.iter().map(|g| g.to_json(cx)).eq(snapshot);
                        if unchanged {
                            this.watch_groups =
                                drafts_from_config(&this.data.watch, false, false, cx);
                            this.watch_active_group = this
                                .watch_active_group
                                .min(this.watch_groups.len().saturating_sub(1));
                        }
                        this.control_msg = Some(
                            if !unchanged {
                                "已保存，后续修改尚未提交"
                            } else if enabled {
                                "锁定提醒已保存并启用"
                            } else {
                                "锁定提醒已停用"
                            }
                            .to_string(),
                        );
                    }
                    err => {
                        this.control_msg = Some(format!(
                            "锁定保存失败 · {}",
                            err.err().unwrap_or_else(|| "服务响应不完整".into())
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn save_watch(&mut self, cx: &mut Context<Self>) {
        self.submit_watch(true, cx);
    }

    pub(super) fn disable_watch(&mut self, cx: &mut Context<Self>) {
        self.submit_watch(false, cx);
    }
    fn add_group(&mut self, cx: &mut Context<Self>) {
        if self.watch_groups.len() >= 24 {
            self.control_msg = Some("最多可保存 24 组锁定提醒".into());
            return;
        }
        self.watch_groups.push(WatchGroupDraft::blank(false, cx));
        self.watch_active_group = self.watch_groups.len() - 1;
    }
    fn duplicate_group(&mut self, gi: usize, cx: &mut Context<Self>) {
        if self.watch_groups.len() >= 24 {
            self.control_msg = Some("最多可保存 24 组锁定提醒".into());
            return;
        }
        if let Some(g) = self.watch_groups.get(gi) {
            let rule = g.to_json(cx);
            let copy = WatchGroupDraft::from_rule(&rule, false, false, cx);
            self.watch_groups.insert(gi + 1, copy);
            self.watch_active_group = gi + 1;
        }
    }
    fn delete_group(&mut self, gi: usize, cx: &mut Context<Self>) {
        if gi >= self.watch_groups.len() {
            return;
        }
        if self.watch_groups.len() == 1 {
            self.watch_groups[0] = WatchGroupDraft::blank(false, cx);
            self.watch_active_group = 0;
        } else {
            self.watch_groups.remove(gi);
            self.watch_active_group = gi.min(self.watch_groups.len() - 1);
        }
    }

    fn group_card(
        &mut self,
        gi: usize,
        captured: &[String],
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let g = &self.watch_groups[gi];
        let bonuses = g.bonuses.clone();
        let nature_up = g.nature_up.clone();
        let nature_down = g.nature_down.clone();
        let natures = g.natures.clone();
        let medals = g.medals.clone();
        let nature_open = g.nature_panel_open;
        let nature_first = g.nature_first;
        let species_open = g.species_dropdown_open;
        let species_input = g.species_input.clone();
        let selected_species = g.species.clone();
        let query = species_input.read(cx).text().trim().to_string();
        let target = if !selected_species.is_empty() {
            selected_species.join(" / ")
        } else {
            query.clone()
        };
        // Search also exposes evolution-chain siblings from petbase (小翼龙 ↔ 翼龙), even if never captured.
        let show_species_results = species_open;
        let filtered_species = if show_species_results {
            evolution::suggestions(&query, captured, &selected_species)
        } else {
            Vec::new()
        };

        let mut bonus_chips: Vec<gpui::AnyElement> = Vec::new();
        for (i, name) in STAT_OPTIONS.iter().enumerate() {
            let active = bonuses.iter().any(|x| x == name);
            bonus_chips.push(
                stat_chip(
                    name,
                    1000 + gi * 100 + i,
                    active,
                    None,
                    move |this| {
                        if let Some(g) = this.watch_groups.get_mut(gi) {
                            toggle(&mut g.bonuses, name);
                        }
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
        let matched = matching_natures(&nature_up, &nature_down);
        let mut medal_chips: Vec<gpui::AnyElement> = Vec::new();
        for (i, name) in MEDAL_OPTIONS.iter().enumerate() {
            let active = medals.iter().any(|x| x == name);
            medal_chips.push(
                watch_chip(
                    (*name).to_string(),
                    1800 + gi * 100 + i,
                    active,
                    move |this| {
                        if let Some(g) = this.watch_groups.get_mut(gi) {
                            toggle(&mut g.medals, name);
                        }
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
        let mut species_options: Vec<gpui::AnyElement> = Vec::new();
        for (i, name) in filtered_species.iter().enumerate() {
            let choice = name.clone();
            let selected = selected_species.iter().any(|x| x == name);
            species_options.push(
                div()
                    .id(("species-opt", gi * 1000 + i))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .bg(rgb(if selected { 0x173e41 } else { 0x19273b }))
                    .text_color(rgb(if selected { 0x66e6c9 } else { 0xc5d4e6 }))
                    .border_1()
                    .border_color(rgb(if selected { 0x397c77 } else { 0x30455c }))
                    .hover(|s| s.bg(rgb(0x1c2b3e)))
                    .child(choice.clone())
                    .child(if selected {
                        div()
                            .text_xs()
                            .text_color(rgb(0x66e6c9))
                            .child("已选")
                            .into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .text_color(rgb(C_MUTED))
                            .child("选择")
                            .into_any_element()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(g) = this.watch_groups.get_mut(gi) {
                            toggle(&mut g.species, &choice);
                            g.species_dropdown_open = true;
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if species_options.is_empty() {
            species_options.push(
                div()
                    .text_xs()
                    .text_color(rgb(C_MUTED))
                    .child(if query.is_empty() {
                        "还没有捕捉记录，可直接输入精灵名称"
                    } else {
                        "没有匹配的精灵，可尝试缩短关键词"
                    })
                    .into_any_element(),
            );
        }
        let mut selected_chips: Vec<gpui::AnyElement> = Vec::new();
        for (i, name) in selected_species.iter().enumerate() {
            let choice = name.clone();
            selected_chips.push(
                div()
                    .id(("selected-species", gi * 100 + i))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(rgb(0x173b41))
                    .border_1()
                    .border_color(rgb(0x2d7771))
                    .text_sm()
                    .text_color(rgb(0x89f5dc))
                    .hover(|s| s.bg(rgb(0x2a2230)).border_color(rgb(0x7b4050)))
                    .child(choice.clone())
                    .child(div().text_xs().text_color(rgb(0x9fb6cc)).child("×"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(g) = this.watch_groups.get_mut(gi) {
                            toggle(&mut g.species, &choice);
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let nature_summary = if !natures.is_empty() {
            format!("已选 {} 个 · {}", natures.len(), natures.join("、"))
        } else if !nature_up.is_empty() || !nature_down.is_empty() {
            format!("按属性匹配 {} 个性格", matched.len())
        } else {
            "不限性格".to_string()
        };
        let nature_summary_line = if nature_first {
            format!("性格优先 · {}", nature_summary)
        } else {
            nature_summary
        };
        let mut nature_panel = div()
            .flex()
            .flex_col()
            .rounded_lg()
            .bg(rgb(0x141f32))
            .border_1()
            .border_color(rgb(if nature_first {
                0x32736d
            } else if nature_open {
                0x395774
            } else {
                0x2a3b55
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(C_FG))
                                    .child("性格"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(if nature_first { 0x74e8ca } else { C_MUTED }))
                                    .child(nature_summary_line),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(controls::toggle(
                                "nature-priority",
                                "性格优先",
                                nature_first,
                                b(&self.data.settings, "reduce_motion"),
                                move |d, _| {
                                    if let Some(g) = d.watch_groups.get_mut(gi) {
                                        g.nature_first = !g.nature_first;
                                    }
                                },
                                cx,
                            ))
                            .child(
                                div()
                                    .ml_2()
                                    .id(("nature-toggle", gi))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgb(0x1c2c44))
                                    .border_1()
                                    .border_color(rgb(0x2a3d55))
                                    .text_xs()
                                    .text_color(rgb(0xc0d3e8))
                                    .child(if nature_open {
                                        "收起 ▾"
                                    } else {
                                        "展开 ▸"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(g) = this.watch_groups.get_mut(gi) {
                                            g.nature_panel_open = !g.nature_panel_open;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            );
        if nature_open {
            let mut plus_chips: Vec<gpui::AnyElement> = Vec::new();
            let mut minus_chips: Vec<gpui::AnyElement> = Vec::new();
            for (i, name) in STAT_OPTIONS.iter().enumerate() {
                let plus_active = nature_up.iter().any(|x| x == name);
                plus_chips.push(
                    stat_chip(
                        name,
                        1200 + gi * 100 + i,
                        plus_active,
                        Some(true),
                        move |this| {
                            if let Some(g) = this.watch_groups.get_mut(gi) {
                                toggle(&mut g.nature_up, name);
                            }
                        },
                        cx,
                    )
                    .into_any_element(),
                );
                let minus_active = nature_down.iter().any(|x| x == name);
                minus_chips.push(
                    stat_chip(
                        name,
                        1400 + gi * 100 + i,
                        minus_active,
                        Some(false),
                        move |this| {
                            if let Some(g) = this.watch_groups.get_mut(gi) {
                                toggle(&mut g.nature_down, name);
                            }
                        },
                        cx,
                    )
                    .into_any_element(),
                );
            }
            let mut nature_chips: Vec<gpui::AnyElement> = Vec::new();
            for (i, &(name, _, _)) in matched.iter().enumerate() {
                let active = natures.iter().any(|x| x == name);
                nature_chips.push(
                    watch_chip(
                        (*name).to_string(),
                        1600 + gi * 100 + i,
                        active,
                        move |this| {
                            if let Some(g) = this.watch_groups.get_mut(gi) {
                                toggle(&mut g.natures, name);
                            }
                        },
                        cx,
                    )
                    .into_any_element(),
                );
            }
            let matched_names: Vec<String> =
                matched.iter().map(|(n, _, _)| (*n).to_string()).collect();
            nature_panel = nature_panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_2p5()
                    .pb_2p5()
                    .child(div().text_xs().text_color(rgb(C_MUTED)).child("提升属性"))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .children(plus_chips),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(C_MUTED))
                            .child("降低属性（可选）"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .children(minus_chips),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .pt_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(C_MUTED))
                                    .child(format!("匹配 {} 个性格", matched.len())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id(("nature-select-all", gi))
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(rgb(0x1a2a3d))
                                            .border_1()
                                            .border_color(rgb(0x2d435d))
                                            .text_xs()
                                            .text_color(rgb(0xb8d1eb))
                                            .child("全选匹配")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(g) = this.watch_groups.get_mut(gi) {
                                                    g.natures = matched_names.clone();
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("nature-clear", gi))
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(rgb(0x141f2d))
                                            .border_1()
                                            .border_color(rgb(0x283b52))
                                            .text_xs()
                                            .text_color(rgb(0x9fb1c5))
                                            .child("清空已选")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(g) = this.watch_groups.get_mut(gi) {
                                                    g.natures.clear();
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id(("nature-results", gi))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .max_h(px(150.))
                            .overflow_y_scroll()
                            .children(nature_chips),
                    ),
            );
        }
        let condition_count = usize::from(!target.is_empty())
            + bonuses.len()
            + usize::from(!natures.is_empty() || !nature_up.is_empty() || !nature_down.is_empty())
            + medals.len();
        div()
            .id(("watch-group", gi))
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .min_w(px(0.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(C_FG))
                                    .child(format!(
                                        "第 {} 组  ·  {} 项条件",
                                        gi + 1,
                                        condition_count
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(C_MUTED))
                                    .child("全中打勾，部分命中画单线，性格只限一个方向时画双线"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id(("group-copy", gi))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgb(0x1c2c44))
                                    .border_1()
                                    .border_color(rgb(0x2a3d55))
                                    .text_xs()
                                    .text_color(rgb(0xa9bfd6))
                                    .hover(|s| s.border_color(rgb(0x54e2c2)))
                                    .child("复制")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.duplicate_group(gi, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id(("group-delete", gi))
                                    .cursor_pointer()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(rgb(0x2a1b20))
                                    .border_1()
                                    .border_color(rgb(0x57313a))
                                    .text_xs()
                                    .text_color(rgb(0xe2a3a9))
                                    .hover(|s| s.border_color(rgb(0xf26b6b)))
                                    .child("删除")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_group(gi, cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(rule_section(
                "目标精灵",
                "可多选同一进化链中的形态",
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(if selected_chips.is_empty() {
                        None
                    } else {
                        Some(
                            div()
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .gap_1()
                                .children(selected_chips),
                        )
                    })
                    .child(if selected_species.is_empty() {
                        div()
                            .text_xs()
                            .text_color(rgb(C_MUTED))
                            .child("输入关键词查找精灵。选中后仅显示同一进化链的成员。")
                            .into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .text_color(rgb(0x66e6c9))
                            .child(format!(
                                "已锁定 {}。移除全部已选项后可搜索其他精灵。",
                                evolution::chain_members(&selected_species[0]).join(" / ")
                            ))
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .h(px(38.))
                            .px_2()
                            .rounded_lg()
                            .bg(rgb(0x0c1520))
                            .border_1()
                            .border_color(rgb(0x2a3d55))
                            .child(div().flex_1().min_w(px(0.)).child(species_input))
                            .child(
                                div()
                                    .id(("species-drop-toggle", gi))
                                    .cursor_pointer()
                                    .px_1()
                                    .text_base()
                                    .text_color(rgb(if show_species_results {
                                        0x66e6c9
                                    } else {
                                        0xb4c5dc
                                    }))
                                    .child(if show_species_results { "▴" } else { "▾" })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(g) = this.watch_groups.get_mut(gi) {
                                            g.species_dropdown_open = !g.species_dropdown_open;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(if show_species_results {
                        div()
                            .id(("species-results", gi))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_2()
                            .rounded_lg()
                            .bg(rgb(0x0b131e))
                            .border_1()
                            .border_color(rgb(0x24364c))
                            .max_h(px(150.))
                            .overflow_y_scroll()
                            .children(species_options)
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    }),
            ))
            .child(rule_section(
                "加成",
                "物攻 · 魔攻 · 生命 · 速度 · 物防 · 魔防",
                div().flex().flex_col().gap_1().child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .children(bonus_chips),
                ),
            ))
            .child(nature_panel)
            .child(rule_section(
                "奖牌",
                "需拥有全部所选奖牌",
                div().flex().flex_col().gap_1().child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .children(medal_chips),
                ),
            ))
    }

    pub(super) fn watch_manage_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let captured = self.captured_species();
        let count = self.watch_groups.len();
        let saved = self.data.watch["groups"].as_array().map_or(0, Vec::len);
        let enabled = b(&self.data.watch, "enabled") && saved > 0;
        let active = self.watch_active_group.min(count.saturating_sub(1));
        let mut rows = Vec::with_capacity(count);
        for (gi, g) in self.watch_groups.iter().enumerate() {
            let target = if g.species.is_empty() {
                g.species_input.read(cx).text().trim().to_string()
            } else {
                g.species.join(" / ")
            };
            let selected = active == gi;
            let mut details = vec![];
            if g.nature_first {
                details.push("性格优先".to_string());
            } else if !g.natures.is_empty() || !g.nature_up.is_empty() || !g.nature_down.is_empty()
            {
                details.push("性格".to_string());
            }
            if !g.bonuses.is_empty() {
                details.push(format!("{} 加成", g.bonuses.len()));
            }
            if !g.medals.is_empty() {
                details.push(format!("{} 奖牌", g.medals.len()));
            }
            rows.push(
                div()
                    .id(("watch-tab", gi))
                    .w_full()
                    .flex_shrink_0()
                    .cursor_pointer()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .px_3()
                    .py_2p5()
                    .rounded_lg()
                    .bg(rgb(if selected { 0x15363e } else { 0x141f32 }))
                    .border_1()
                    .border_color(rgb(if selected { 0x348b80 } else { 0x263750 }))
                    .hover(|s| s.border_color(rgb(0x54e2c2)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(if selected { 0x54e2c2 } else { C_MUTED }))
                                    .child(format!("{:02}", gi + 1)),
                            )
                            .child(
                                div()
                                    .min_w(px(0.))
                                    .flex_1()
                                    .truncate()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_size(px(14.))
                                    .text_color(rgb(if selected { 0xd4fff6 } else { C_FG }))
                                    .child(if target.is_empty() {
                                        "未指定精灵".into()
                                    } else {
                                        target
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(if selected { 0x98d9cb } else { C_MUTED }))
                            .child(if details.is_empty() {
                                "不限其他条件".into()
                            } else {
                                details.join(" · ")
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.watch_active_group = gi;
                        cx.notify();
                    })),
            );
        }
        let card = self.group_card(active, &captured, cx).into_any_element();
        div()
            .size_full()
            .text_color(rgb(C_FG))
            .font_family("Microsoft YaHei UI")
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(7.)).rounded_full().bg(rgb(if enabled {
                                0x54e2c2
                            } else {
                                C_MUTED
                            })))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(if enabled { 0x73e7ca } else { C_MUTED }))
                                    .child(if enabled {
                                        format!("已启用 {} 组", saved)
                                    } else {
                                        "提醒已停用".to_string()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .flex_wrap()
                            .child(editor_button(
                                "＋ 新建分组",
                                2001,
                                false,
                                |this, cx| this.add_group(cx),
                                cx,
                            ))
                            .child(controls::toggle(
                                "watch-switch",
                                "锁定提醒",
                                enabled,
                                b(&self.data.settings, "reduce_motion"),
                                move |d, cx| {
                                    if enabled {
                                        d.disable_watch(cx)
                                    } else {
                                        d.save_watch(cx)
                                    }
                                },
                                cx,
                            ))
                            .child(editor_button(
                                if self.watch_saving {
                                    "正在保存…"
                                } else {
                                    "保存并启用"
                                },
                                2002,
                                true,
                                |this, cx| this.save_watch(cx),
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .gap_4()
                    .child(
                        div()
                            .id("watch-group-rail")
                            .w(gpui::relative(0.23))
                            .max_w(px(230.))
                            .min_w(px(142.))
                            .flex_shrink_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .pb_1()
                                    .text_sm()
                                    .text_color(rgb(C_MUTED))
                                    .child(format!("分组  ·  {count} / 24")),
                            )
                            .children(rows),
                    )
                    .child(
                        div()
                            .id(("watch-group-editor-scroll", active))
                            .flex_1()
                            .min_w(px(0.))
                            .min_h(px(0.))
                            .overflow_y_scroll()
                            .child(card),
                    ),
            )
    }
}
