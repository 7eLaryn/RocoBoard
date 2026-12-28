//! Filter once per data/query change. Only the visible rows are laid out.
use super::*;
use gpui::{uniform_list, AnyElement, FontWeight, ScrollStrategy};
use shell::tool;

#[derive(PartialEq, Eq)]
struct Key {
    wild: bool,
    quick: usize,
    asc: bool,
    hide_ended: bool,
    only_longqi: bool,
    medal: u8,
    body: u8,
    voice: u8,
    muts: u16,
    name: String,
    nature_up: u8,
    nature_down: u8,
    perfect: bool,
    query: String,
}
const FILTER_STATS: [&str; 6] = ["物攻", "魔攻", "生命", "速度", "物防", "魔防"];

fn name_filter_matches(row: &Value, query: &str) -> bool {
    query.is_empty()
        || ["species", "name", "species_hint"].iter().any(|key| {
            row[*key]
                .as_str()
                .is_some_and(|value| value.to_lowercase().contains(query))
        })
}

fn nature_filter_matches(row: &Value, key: &str, mask: u8) -> bool {
    mask == 0
        || watch_view::nature_stat(&row[key]).is_some_and(|actual| {
            FILTER_STATS
                .iter()
                .enumerate()
                .any(|(index, stat)| mask & (1 << index) != 0 && actual == *stat)
        })
}

pub(super) struct Index {
    key: Key,
    ids: Vec<usize>,
    counts: [usize; 5],
}
struct Search<'a> {
    query: &'a str,
    direction: Option<&'static str>,
    fold_case: bool,
}
impl<'a> Search<'a> {
    fn new(normalized: &'a str) -> Self {
        let (query, direction) = if let Some(q) = normalized.strip_suffix('↑') {
            (q.trim_end(), Some("nature_up"))
        } else if let Some(q) = normalized.strip_suffix('↓') {
            (q.trim_end(), Some("nature_down"))
        } else {
            (normalized, None)
        };
        Self {
            query,
            direction,
            fold_case: query.chars().any(char::is_lowercase),
        }
    }

    fn matches(&self, row: &Value) -> bool {
        let contains = |s: &str| {
            s.contains(self.query)
                || (self.fold_case
                    && s.chars().any(char::is_uppercase)
                    && s.to_lowercase().contains(self.query))
        };
        if let Some(key) = self.direction {
            return watch_view::nature_stat(&row[key]).is_some_and(contains);
        }
        self.query.is_empty()
            || [
                "species",
                "name",
                "nature",
                "nature_up",
                "nature_down",
                "species_hint",
            ]
            .iter()
            .any(|k| row[*k].as_str().is_some_and(contains))
            || ["types", "medal_names"].iter().any(|k| {
                row[*k]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .any(contains)
            })
    }
}
impl Index {
    fn new(key: Key, rows: &[Value]) -> Self {
        let mut counts = [0, 0, 0, 0, 0];
        let mut matches = Vec::with_capacity(rows.len());
        let search = Search::new(&key.query);
        let time = if key.wild {
            "captured_at"
        } else {
            "started_at"
        };
        for (i, row) in rows.iter().enumerate() {
            if key.hide_ended && row["pet_state"] == "ended" {
                continue;
            }
            counts[0] += 1;
            if !key.wild {
                let caught = b(row, "caught");
                let active = b(row, "in_battle") && !b(row, "settled");
                let special = board_style::mutation::for_row(row).is_some();
                counts[1] += usize::from(caught);
                counts[2] += usize::from(b(row, "from_longqi"));
                counts[3] += usize::from(active);
                counts[4] += usize::from(special);
                if match key.quick {
                    1 => !caught,
                    2 => !special,
                    3 => !active,
                    _ => false,
                } {
                    continue;
                }
            }
            if filters_pass(
                row,
                key.only_longqi,
                key.medal,
                key.body,
                key.voice,
                key.muts,
            ) && name_filter_matches(row, &key.name)
                && nature_filter_matches(row, "nature_up", key.nature_up)
                && nature_filter_matches(row, "nature_down", key.nature_down)
                && (!key.perfect || board_style::watch::full(&row["watch_eval"]))
                && search.matches(row)
            {
                matches.push((i, row[time].as_f64().unwrap_or_default()));
            }
        }
        // Read the JSON timestamp once per result. Preserve source order on ties.
        matches.sort_by(|a, b| {
            if key.asc {
                a.1.total_cmp(&b.1)
            } else {
                b.1.total_cmp(&a.1)
            }
        });
        let ids = matches.into_iter().map(|(i, _)| i).collect();
        Self { key, ids, counts }
    }
}
fn columns(w: f32, zoom: f32) -> usize {
    (((w + 12.) / (316. * zoom + 12.)).floor() as usize).max(1)
}
fn chip(i: usize, label: &'static str, selected: bool, cx: &mut Context<Dashboard>) -> AnyElement {
    let icon = i
        .checked_sub(7)
        .and_then(|i| MUT_KEYS.get(i))
        .and_then(|key| board_style::mutation::filter_icon(key));
    div()
        .id(("filter", i))
        .cursor_pointer()
        .flex_shrink_0()
        .h(px(26.))
        .px(px(9.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(13.))
        .text_color(rgb(if selected { MINT } else { 0xb2c3d9 }))
        .when(selected, |d| d.bg(rgb(0x183f41)))
        .hover(|s| s.bg(rgb(0x273b53)).text_color(rgb(C_FG)))
        .when_some(icon, |d, path| {
            d.gap(px(4.)).child(img(path).size(px(17.)).flex_shrink_0())
        })
        .child(label)
        .on_click(cx.listener(move |d, _, _, cx| {
            match i {
                1 | 2 => {
                    d.medal_filter = if d.medal_filter == i as u8 {
                        0
                    } else {
                        i as u8
                    }
                }
                3 | 4 => d.size_filter ^= 1 << (i - 3),
                5 | 6 => d.voice_filter ^= 1 << (i - 5),
                7..=12 => d.mut_filter = (d.mut_filter & 63) ^ (1 << (i - 7)),
                13 => d.mut_filter = if d.mut_filter == 64 { 0 } else { 64 },
                15 => d.perfect_filter = !d.perfect_filter,
                _ => d.clear_filters(cx),
            }
            if (3..=6).contains(&i) && d.medal_filter == 2 {
                d.medal_filter = 0;
            }
            if i == 2 && d.medal_filter == 2 {
                d.size_filter = 0;
                d.voice_filter = 0;
            }
            d.reset_pages();
            cx.notify();
        }))
        .into_any_element()
}
fn nature_chip(
    up: bool,
    index: usize,
    label: &'static str,
    selected: bool,
    cx: &mut Context<Dashboard>,
) -> AnyElement {
    let accent = if up {
        board_style::NATURE_UP
    } else {
        board_style::NATURE_DOWN
    };
    div()
        .id(if up {
            ("filter-plus", index)
        } else {
            ("filter-minus", index)
        })
        .cursor_pointer()
        .flex_shrink_0()
        .h(px(26.))
        .px(px(9.))
        .rounded(px(6.))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(13.))
        .text_color(rgb(if selected { accent } else { 0xb2c3d9 }))
        .when(selected, |d| {
            d.bg(rgb(if up { 0x173a35 } else { 0x3d252b }))
        })
        .hover(move |s| s.bg(rgb(0x273b53)).text_color(rgb(accent)))
        .child(label)
        .on_click(cx.listener(move |d, _, _, cx| {
            if up {
                d.nature_up_filter ^= 1 << index;
            } else {
                d.nature_down_filter ^= 1 << index;
            }
            d.reset_pages();
            cx.notify();
        }))
        .into_any_element()
}
impl Dashboard {
    pub(super) fn top(&mut self) {
        self.scroll = UniformListScrollHandle::default();
        self.cards.clear();
        self.wild_cards.clear();
    }
    pub(super) fn reset_pages(&mut self) {
        self.wild_page = 0;
        self.set_page(0);
    }
    fn clear_filters(&mut self, cx: &mut Context<Self>) {
        self.quick_filter = 0;
        self.medal_filter = 0;
        self.size_filter = 0;
        self.voice_filter = 0;
        self.mut_filter = 0;
        self.nature_up_filter = 0;
        self.nature_down_filter = 0;
        self.perfect_filter = false;
        self.name_query.clear();
        self.name_search
            .update(cx, |i, cx| i.set_text_silent("", cx));
        self.query.clear();
        self.search.update(cx, |i, cx| i.set_text_silent("", cx));
        self.reset_pages();
    }
    fn filter_bar(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let label = |s: &'static str| {
            div()
                .text_size(px(12.))
                .mr(px(5.))
                .text_color(rgb(C_DIM))
                .child(s)
        };
        let group = || {
            div()
                .flex()
                .items_center()
                .gap(px(3.))
                .whitespace_nowrap()
                .flex_shrink_0()
        };
        let mut first = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(if width > 850. { 20. } else { 5. }));
        let mut name_box = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .w(px(if width > 850. { 194. } else { 164. }))
            .h(px(30.))
            .px(px(8.))
            .rounded(px(7.))
            .bg(rgb(0x0b1625))
            .border_1()
            .border_color(rgb(0x2a405a))
            .child(shell::icon("\u{e721}", 13., C_MUTED))
            .child(div().flex_1().min_w_0().child(self.name_search.clone()));
        if !self.name_query.is_empty() {
            name_box = name_box.child(
                div()
                    .id("filter-name-clear")
                    .cursor_pointer()
                    .child(shell::icon("\u{e711}", 11., C_MUTED))
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.name_search.update(cx, |i, cx| i.set_text_silent("", cx));
                    })),
            );
        }
        first = first.child(group().child(label("名称")).child(name_box));
        if !self.wild_page_open {
            first = first.child(chip(15, "完美命中", self.perfect_filter, cx));
        }

        for (i, title, a, b) in [
            (1, "奖牌", "有奖牌", "无奖牌"),
            (3, "体型", "大块头", "小不点"),
            (5, "声音", "婉转声", "粗嗓门"),
        ] {
            let flags = match i {
                1 => self.medal_filter,
                3 => self.size_filter,
                _ => self.voice_filter,
            };
            first = first.child(
                group()
                    .child(label(title))
                    .child(chip(i, a, flags & 1 != 0, cx))
                    .child(chip(i + 1, b, flags & 2 != 0, cx)),
            );
        }
        let mut plus = group().child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .mr(px(2.))
                .text_color(rgb(board_style::NATURE_UP))
                .child("加"),
        );
        let mut minus = group().child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .mr(px(2.))
                .text_color(rgb(board_style::NATURE_DOWN))
                .child("减"),
        );
        for (i, stat) in FILTER_STATS.iter().enumerate() {
            plus = plus.child(nature_chip(
                true,
                i,
                stat,
                self.nature_up_filter & (1 << i) != 0,
                cx,
            ));
            minus = minus.child(nature_chip(
                false,
                i,
                stat,
                self.nature_down_filter & (1 << i) != 0,
                cx,
            ));
        }
        let nature_row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(if width > 850. { 20. } else { 8. }))
            .child(label("性格加成"))
            .child(plus)
            .child(minus);

        let mut second = group().child(label("突变"));
        for (i, name) in ["异色", "炫彩", "异色炫彩", "奇异", "污染", "混血", "无突变"]
            .into_iter()
            .enumerate()
        {
            second = second.child(chip(i + 7, name, self.mut_filter & (1 << i) != 0, cx));
        }
        second = second
            .child(div().flex_1())
            .child(chip(14, "重置筛选", false, cx));
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(4.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(11.))
            .bg(rgb(0x101c2e))
            .border_1()
            .border_color(rgb(0x20314a))
            .child(first)
            .child(nature_row)
            .child(second)
            .into_any_element()
    }
    fn summary(&self, count: [usize; 5], width: f32, cx: &mut Context<Self>) -> AnyElement {
        let mut band = div()
            .flex()
            .items_center()
            .gap(px(if width > 900. { 17. } else { 10. }))
            .h(px(36.))
            .flex_shrink_0();
        if !self.wild_page_open {
            let mut tabs = div()
                .flex()
                .items_center()
                .gap(px(if width > 960. { 12. } else { 3. }));
            for (i, (name, num)) in [
                ("全部", count[0]),
                ("已捕捉", count[1]),
                ("突变", count[4]),
                ("进行中", count[3]),
                ("龙棋士", count[2]),
            ]
            .into_iter()
            .enumerate()
            {
                let selected = i == self.quick_filter;
                tabs = tabs.child(
                    div()
                        .id(("quick", i))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .h(px(35.))
                        .px(px(4.))
                        .whitespace_nowrap()
                        .border_b_2()
                        .border_color(if selected {
                            rgb(MINT).into()
                        } else {
                            gpui::transparent_black()
                        })
                        .text_size(px(14.))
                        .text_color(rgb(if selected { C_FG } else { C_MUTED }))
                        .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .hover(|s| s.text_color(rgb(MINT)))
                        .child(name)
                        .when(width > 966. || selected, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.))
                                    .font_family("Segoe UI")
                                    .px(px(6.))
                                    .py(px(1.))
                                    .rounded(px(5.))
                                    .text_color(rgb(if selected { MINT } else { 0xa8bdd2 }))
                                    .bg(rgb(if selected { 0x183b3c } else { 0x1a293c }))
                                    .child(num.to_string()),
                            )
                        })
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.quick_filter = i;
                            d.set_page(0);
                            cx.notify();
                        })),
                );
            }
            band = band.child(tabs);
        } else {
            let on = b(&self.data.settings, "capture_outside_enabled");
            band = band.child(
                div()
                    .text_size(px(16.))
                    .text_color(rgb(if on { MINT } else { C_GOLD }))
                    .child(format!(
                        "{}   ·   共 {} 只",
                        if on {
                            "记录已开启"
                        } else {
                            "记录已关闭"
                        },
                        count[0]
                    )),
            );
        }
        let asc = if self.wild_page_open {
            self.wild_sort_asc
        } else {
            self.sort_asc
        };
        band = band.child(div().flex_1());
        if !self.wild_page_open && width > 838. {
            let zoom = |up: bool| {
                move |d: &mut Dashboard, _: &mut Context<Dashboard>| {
                    d.card_zoom = ((d.card_zoom * 10.).round() + if up { 1. } else { -1. })
                        .clamp(8., 13.)
                        / 10.;
                    save_zoom(d.card_zoom);
                    d.top();
                }
            };
            band = band.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(tool("smaller", "", "\u{e921}", false, zoom(false), cx))
                    .child(
                        div()
                            .text_size(px(12.))
                            .w(px(38.))
                            .text_center()
                            .text_color(rgb(C_MUTED))
                            .child(format!("{:.0}%", self.card_zoom * 100.)),
                    )
                    .child(tool("larger", "", "\u{e710}", false, zoom(true), cx)),
            );
        }
        let filtered = self.medal_filter | self.size_filter | self.voice_filter != 0
            || self.mut_filter != 0
            || self.nature_up_filter != 0
            || self.nature_down_filter != 0
            || !self.name_query.is_empty()
            || (!self.wild_page_open && self.perfect_filter);
        band.child(tool(
            "sort",
            if asc { "最早在前" } else { "最新在前" },
            "\u{e8cb}",
            false,
            |d, _| {
                if d.wild_page_open {
                    d.wild_sort_asc = !d.wild_sort_asc;
                    d.wild_page = 0;
                    d.top();
                } else {
                    d.sort_asc = !d.sort_asc;
                    d.set_page(0);
                }
            },
            cx,
        ))
        .child(tool(
            "fold",
            if self.filters_open {
                "收起筛选"
            } else if filtered {
                "已筛选"
            } else {
                "筛选"
            },
            "\u{e71c}",
            filtered,
            |d, _| d.filters_open = !d.filters_open,
            cx,
        ))
        .into_any_element()
    }
    fn pager(&self, total: usize, page: usize, pages: usize, cx: &mut Context<Self>) -> AnyElement {
        let start = page * self.page_size;
        let mut bar = div()
            .flex()
            .items_center()
            .h(px(45.))
            .flex_shrink_0()
            .gap(px(5.))
            .text_size(px(if self.wild_page_open { 14. } else { 12. }))
            .text_color(rgb(C_MUTED))
            .child(format!(
                "{} – {}   /   共 {} {}",
                if total == 0 { 0 } else { start + 1 },
                (start + self.page_size).min(total),
                total,
                if self.wild_page_open { "只" } else { "场" }
            ))
            .child(div().flex_1());
        let window = page_window(page, pages);
        let next_index = window.len() + 1;
        for (i, p) in std::iter::once(page.checked_sub(1))
            .chain(window)
            .chain(std::iter::once((page + 1 < pages).then_some(page + 1)))
            .enumerate()
        {
            let prev = i == 0;
            let next = i == next_index;
            let active = !prev && !next && p == Some(page);
            let name = if prev {
                "‹".to_string()
            } else if next {
                "›".to_string()
            } else {
                p.map(|n| (n + 1).to_string()).unwrap_or_else(|| "…".into())
            };
            let btn = div()
                .id(("pager", i))
                .min_w(px(29.))
                .h(px(28.))
                .px_1()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(7.))
                .text_size(px(if prev || next { 20. } else { 13. }))
                .child(name)
                .when(active, |d| {
                    d.bg(rgb(MINT))
                        .text_color(rgb(0x0b282c))
                        .font_weight(FontWeight::BOLD)
                });
            bar = bar.child(if let Some(n) = p.filter(|_| !active) {
                btn.cursor_pointer()
                    .hover(|s| s.bg(rgb(0x263850)))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        if d.wild_page_open {
                            d.wild_page = n;
                            d.top();
                        } else {
                            d.set_page(n);
                        }
                        cx.notify();
                    }))
            } else {
                btn
            });
        }
        bar.into_any_element()
    }
    fn empty(&self, has_history: bool, cx: &mut Context<Self>) -> AnyElement {
        let (title, tip) = if !self.data.online {
            (
                "暂时无法连接看板服务",
                "正在自动重连，服务恢复后会继续同步。",
            )
        } else if has_history
            && self.hide_ended
            && !self.wild_page_open
            && self.data.rows.iter().all(|r| r["pet_state"] == "ended")
        {
            ("已结束的记录已隐藏", "可在偏好设置中切换为显示。")
        } else if has_history {
            ("没有匹配的记录", "可调整精灵名称、奖牌或突变条件。")
        } else if self.wild_page_open && !b(&self.data.settings, "capture_outside_enabled") {
            (
                "战外捕捉已关闭",
                "在偏好设置中开启记录后，新捕捉会出现在这里。",
            )
        } else if self.offline_mode {
            ("当前为离线模式", "此模式只读取本地历史，不会连接工具箱。")
        } else if !self.data.toolbox_connected {
            (
                "等待工具箱数据",
                "请打开已安装的工具箱，连接后会自动同步记录。",
            )
        } else {
            ("还没有记录", "新的记录会自动出现在这里。")
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap_3()
            .child(
                div()
                    .size(px(72.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(linear_gradient(
                        145.,
                        linear_color_stop(rgb(0x183441), 0.),
                        linear_color_stop(rgb(0x122034), 1.),
                    ))
                    .border_1()
                    .border_color(rgb(0x224451))
                    .child(shell::mark()),
            )
            .child(div().text_size(px(18.)).child(title))
            .child(div().text_sm().text_color(rgb(C_MUTED)).child(tip))
            .when(has_history, |d| {
                d.child(tool(
                    "clear",
                    "重置筛选",
                    "",
                    false,
                    |d, cx| d.clear_filters(cx),
                    cx,
                ))
            })
            .into_any_element()
    }
    pub(super) fn history(&mut self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let wild = self.wild_page_open;
        let key = Key {
            wild,
            quick: self.quick_filter,
            asc: if wild {
                self.wild_sort_asc
            } else {
                self.sort_asc
            },
            hide_ended: !wild && self.hide_ended,
            only_longqi: !wild && self.quick_filter == 4,
            medal: self.medal_filter,
            body: self.size_filter,
            voice: self.voice_filter,
            muts: self.mut_filter,
            name: self.name_query.clone(),
            nature_up: self.nature_up_filter,
            nature_down: self.nature_down_filter,
            perfect: !wild && self.perfect_filter,
            query: self.query.clone(),
        };
        let rows = if wild {
            &self.data.wild
        } else {
            &self.data.rows
        };
        if self.index.as_ref().is_none_or(|i| i.key != key) {
            self.index = Some(Index::new(key, rows));
            self.cards.clear();
            self.wild_cards.clear();
        }
        let index = self.index.as_ref().unwrap();
        let total = index.ids.len();
        let pages = total.div_ceil(self.page_size).max(1);
        let page = if wild {
            &mut self.wild_page
        } else {
            &mut self.page
        };
        *page = (*page).min(pages - 1);
        let page = *page;
        let start = page * self.page_size;
        let slice = &index.ids[start..(start + self.page_size).min(total)];
        let w = width - 40.;
        let z = self.card_zoom;
        let cols = if wild { 1 } else { columns(w, z) };
        let tracked = !wild
            && slice
                .iter()
                .any(|i| watch_view::tracked(&rows[*i]["watch_eval"]));
        let height = if wild {
            wild_page::ROW_HEIGHT
        } else {
            ((if tracked { 278. } else { 248. }) * z).ceil() + 12.
        };
        if let Some(item) = self.debug_scroll_item.take() {
            if !slice.is_empty() {
                self.scroll
                    .scroll_to_item(item.min(slice.len() - 1) / cols, ScrollStrategy::Top);
            }
        }
        self.fx_active = false;
        let owner = cx.entity();
        let mut body = div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(20.))
            .gap(px(10.))
            .pt(px(1.))
            .child(self.summary(index.counts, width, cx))
            .when(self.filters_open, |d| {
                let filters = self.filter_bar(width, cx);
                if b(&self.data.settings, "reduce_motion") {
                    d.child(filters)
                } else {
                    d.child(div().flex_shrink_0().child(filters).with_animation(
                        "show-filters",
                        Animation::new(Duration::from_millis(125)),
                        |d, p| d.opacity(0.35 + 0.65 * p),
                    ))
                }
            });
        if wild {
            body = body.child(wild_page::legend(w));
        }
        if total == 0 {
            return body
                .child(self.empty(!rows.is_empty(), cx))
                .into_any_element();
        }
        let items = slice.to_vec();
        let list = uniform_list(
            if wild { "captures" } else { "battles" },
            items.len().div_ceil(cols),
            move |range, _, cx| {
                owner.update(cx, |d, cx| {
                    // The layout probe asks for row zero before the real viewport.
                    // Only the final (visible) range should keep an animation alive.
                    d.fx_active = false;
                    range
                        .map(|line| {
                            let part = &items[line * cols..((line + 1) * cols).min(items.len())];
                            let mut lineview = div()
                                .w_full()
                                .h(px(height))
                                .when(wild, |d| d.pb(px(wild_page::ROW_GAP)))
                                .when(!wild, |d| d.p(px(board_style::GRID_BLEED)))
                                .flex()
                                .gap(px(12.));
                            for &i in part {
                                if wild {
                                    lineview = lineview.child(d.wild_row(i, w, cx));
                                } else {
                                    let row = &d.data.rows[i];
                                    d.fx_active |= effects::animates(visual_kind(row));
                                    lineview = lineview.child(d.card(i, z, tracked, cx));
                                }
                            }
                            for _ in part.len()..cols {
                                lineview = lineview.child(div().flex_1().p(px(13. * z)).border_1());
                            }
                            lineview
                        })
                        .collect()
                })
            },
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .w_full();
        // Expand the viewport into the existing gaps. This keeps the cards' original
        // bounds while allowing light on the top row and along both outer columns.
        let viewport = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .when(!wild, |d| {
                d.mx(px(-board_style::GRID_BLEED))
                    .mt(px(-board_style::GRID_BLEED))
            })
            .child(list);
        body.child(viewport)
            .child(self.pager(total, page, pages, cx))
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn grid_has_room_at_all_supported_zooms() {
        for w in 660..=2200 {
            for step in 8..=13 {
                let z = step as f32 / 10.;
                let n = columns(w as f32, z) as f32;
                assert!((w as f32 - 12. * (n - 1.)) / n >= 316. * z - 0.01);
            }
        }
    }
    #[test]
    fn filter_search_and_time_are_consistent() {
        let rows = [
            json!({"species":"雪花","types":["冰"],"started_at":1,"nature":"稳重","medal_names":["小不点"]}),
            json!({"species":"夏天","types":["火"],"started_at":3}),
            json!({"species":"雪人","types":["冰"],"started_at":2}),
        ];
        let mut key = Key {
            wild: false,
            quick: 0,
            asc: false,
            hide_ended: false,
            only_longqi: false,
            medal: 0,
            body: 0,
            voice: 0,
            muts: 0,
            name: String::new(),
            nature_up: 0,
            nature_down: 0,
            perfect: false,
            query: "冰".into(),
        };
        let index = Index::new(key, &rows);
        assert_eq!(index.ids, [2, 0]);
        key = index.key;
        key.body = 2;
        assert_eq!(Index::new(key, &rows).ids, [0]);
        assert!(Search::new("稳重").matches(&rows[0]));
        assert!(!filters_pass(&rows[0], true, 0, 0, 0, 0));
    }

    #[test]
    fn search_handles_directions_names_and_case_insensitive_aliases() {
        let row = json!({"name":"WildA","nature_up":"魔防","nature_down":"物攻","types":["草"]});
        for q in ["魔防↑", "魔防 ↑", "物攻↓", "物攻", "↑", "草", "wilda"] {
            assert!(Search::new(q).matches(&row), "{q}");
        }
        for q in ["魔防↓", "物攻↑", "速度"] {
            assert!(!Search::new(q).matches(&row));
        }
        assert!(!Search::new("↓").matches(&json!({"nature_down":"—"})));
    }
    #[test]
    fn mutation_filter_matches_only_the_displayed_symbol() {
        let row = json!({"mutation_tags":[{"key":"shiny","exact":false},{"key":"pollution","exact":true}]});
        assert!(filters_pass(&row, false, 0, 0, 0, 16));
        assert!(!filters_pass(&row, false, 0, 0, 0, 1));
        assert!(!filters_pass(&row, false, 0, 0, 0, 64));
        assert!(filters_pass(
            &json!({"mutation_tags":[]}),
            false,
            0,
            0,
            0,
            64
        ));
        assert!(!filters_pass(&row, false, 1, 0, 0, 16));
    }

    #[test]
    fn name_raised_lowered_and_perfect_hit_filters_combine_correctly() {
        let rows = [
            json!({"species":"小翼龙","name":"小翼龙","nature":"固执","nature_up":"物攻","nature_down":"魔攻","started_at":4,
                   "watch_eval":{"tracked":true,"full":true}}),
            json!({"species":"翼龙","name":"翼龙","nature":"开朗","nature_up":"速度","nature_down":"魔攻","started_at":3,
                   "watch_eval":{"tracked":true,"full":false}}),
            json!({"species":"小翼龙","name":"小翼龙","nature":"大胆","nature_up":"物防","nature_down":"物攻","started_at":2,
                   "watch_eval":{"tracked":true,"full":false}}),
            json!({"species":"小翼龙","name":"小翼龙","nature":"固执","nature_up":"物攻","nature_down":"物防","started_at":1,
                   "watch_eval":{"tracked":false,"full":true}}),
            json!({"species":"火神","name":"火神","nature":"坦率","nature_up":"—","nature_down":"—","started_at":0}),
        ];
        let key = |name: &str, up: u8, down: u8, perfect: bool| Key {
            wild: false,
            quick: 0,
            asc: true,
            hide_ended: false,
            only_longqi: false,
            medal: 0,
            body: 0,
            voice: 0,
            muts: 0,
            name: name.into(),
            nature_up: up,
            nature_down: down,
            perfect,
            query: String::new(),
        };
        // Dedicated name filter searches only the pet's own names/hints, case-insensitively.
        assert_eq!(Index::new(key("小翼", 0, 0, false), &rows).ids, [3, 2, 0]);
        assert!(name_filter_matches(&json!({"species":"WildA"}), "wilda"));
        assert!(!name_filter_matches(
            &json!({"nature":"固执","types":["火"]}),
            "固执"
        ));
        // STAT order: 物攻 bit0, 魔攻 bit1, 生命 bit2, 速度 bit3, 物防 bit4, 魔防 bit5.
        let atk = 1 << 0;
        let speed = 1 << 3;
        let magic_down = 1 << 1;
        assert_eq!(Index::new(key("", atk, 0, false), &rows).ids, [3, 0]);
        assert_eq!(Index::new(key("", 0, magic_down, false), &rows).ids, [1, 0]);
        // Within one direction multiple choices are OR; raised + lowered together are AND.
        assert_eq!(
            Index::new(key("", atk | speed, 0, false), &rows).ids,
            [3, 1, 0]
        );
        assert_eq!(
            Index::new(key("", atk | speed, magic_down, false), &rows).ids,
            [1, 0]
        );
        // Neutral/missing nature never passes an active raise/lower constraint.
        assert_eq!(Index::new(key("", 0, 1 << 4, false), &rows).ids, [3]);
        // Perfect hit requires tracked=true AND full=true; an untracked row claiming full is rejected.
        assert_eq!(Index::new(key("", 0, 0, true), &rows).ids, [0]);
        assert_eq!(Index::new(key("", atk, 0, true), &rows).ids, [0]);
        assert_eq!(
            Index::new(key("小翼", atk, magic_down, true), &rows).ids,
            [0]
        );
        assert!(Index::new(key("火", 0, 0, true), &rows).ids.is_empty());
    }
}
