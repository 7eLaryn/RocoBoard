//! Compact layout for the 470 x 184 logical window. Reserve a separate row for
//! the previous capture and keep all data inside normal flex layout.
use super::*;
use board_style::watch::{self, Group};
use gpui::{Animation, AnimationExt, AnyElement, Div, FontWeight, StyleRefinement};
use std::path::Path;

pub(super) const MINT: u32 = 0x54e2c2;
pub(super) const GOLD: u32 = 0xffd483;
pub(super) const LIGHT: u32 = 0xf2f6ff;
pub(super) const MUTED: u32 = 0xa2b6ce;

pub(super) fn line() -> Div {
    div().flex().flex_row().items_center().whitespace_nowrap()
}

pub(super) fn text(value: impl Into<gpui::SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_size(dp(size))
        .text_color(rgb(color))
        .child(value.into())
}

pub(super) fn divider() -> Div {
    div()
        .w(dp(1.))
        .h(dp(14.))
        .flex_shrink_0()
        .bg(rgb_hsla(0xa8c4e5, 0.22))
}

pub(super) fn watched(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn watch_badge(eval: &Value, zoom: f32, width: f32) -> Option<Div> {
    if !watched(eval, "tracked") {
        return None;
    }
    static ICONS: OnceLock<&'static Path> = OnceLock::new();
    let icons = ICONS.get_or_init(|| {
        let bundled = Path::new("resources/icons");
        if bundled.is_dir() {
            bundled
        } else {
            Path::new("3-战斗看板/icons")
        }
    });
    watch::summary(eval, icons, zoom, width)
}

pub(super) fn matched_medal(eval: &Value, name: &Value) -> bool {
    watched(eval, "tracked")
        && name.is_string()
        && eval["matched_medals"]
            .as_array()
            .is_some_and(|items| items.contains(name))
}

fn state_chip(row: &Value, reduced: bool) -> Option<AnyElement> {
    let label = row["state_label"].as_str().filter(|s| !s.is_empty())?;
    let color = match row["pet_state"].as_str() {
        Some("fighting") => 0x87c9ff,
        Some("shield_broken") => GOLD,
        Some("caught") => MINT,
        _ => MUTED,
    };
    let chip = line()
        .flex_shrink_0()
        .gap(dp(5.))
        .h(dp(24.))
        .px(dp(9.))
        .rounded(dp(7.))
        .bg(rgb_hsla(color, 0.12))
        .child(div().size(dp(5.)).rounded_full().bg(rgb(color)))
        .child(text(label.to_owned(), 12.5, color).font_weight(FontWeight::SEMIBOLD));
    Some(if reduced {
        chip.into_any_element()
    } else {
        chip.with_animation(
            ("encounter-state", color as usize),
            Animation::new(Duration::from_millis(160)).with_easing(|p| 1. - (1. - p).powi(3)),
            |chip, t| chip.opacity(0.56 + 0.44 * t),
        )
        .into_any_element()
    })
}

fn header(row: &Value, tags: &[Value], nick_color: u32, reduced: bool, zoom: f32) -> Div {
    let species = s(row, "species");
    let face = line()
        .size(dp(59.))
        .flex_shrink_0()
        .justify_center()
        .rounded(dp(13.))
        .bg(rgb_hsla(nick_color, 0.065))
        .child(
            if let Some(path) = row["head_icon"].as_str().and_then(icon_path) {
                img(path).size(dp(58.)).into_any_element()
            } else {
                text(
                    species.chars().next().unwrap_or('·').to_string(),
                    24.,
                    nick_color,
                )
                .into_any_element()
            },
        );
    // Only the name can shrink, so a very long name cannot displace status, level or HP.
    let size = match species.chars().count() {
        0..=5 => 22.,
        6..=7 => 19.,
        _ => 16.,
    };
    let mut top = line().w_full().gap(dp(6.)).h(dp(30.)).child(
        text(species, size, nick_color)
            .font_weight(FontWeight::BOLD)
            .min_w_0()
            .truncate(),
    );
    if let Some(gender) = row["gender"]
        .as_str()
        .filter(|s| !s.is_empty() && *s != "—")
    {
        let color = match gender.chars().next() {
            Some('♀') => 0xff90cb,
            Some('♂') => 0x7cc4ff,
            _ => MUTED,
        };
        top = top.child(text(gender.to_owned(), 15., color).flex_shrink_0());
    }
    if let Some(level) = row["level"].as_i64() {
        top = top.child(text(format!("Lv.{level}"), 13., 0xc0cfe2).flex_shrink_0());
    }
    if let Some(hp) = row["hp"].as_i64() {
        top = top.child(text(format!("血量 {hp}"), 13., 0x84e5b6).flex_shrink_0());
    }
    if let Some(dice) = row["dice_text"].as_str().filter(|s| !s.is_empty()) {
        top = top.child(text(dice.to_owned(), 13., MUTED).flex_shrink_0());
    }
    top = top.child(div().flex_1()).children(state_chip(row, reduced));

    let eval = &row["watch_eval"];
    let mut lower = line().w_full().h(dp(25.)).gap(dp(5.)).overflow_hidden();
    let icons = str_list(row, "type_icons");
    let names = str_list(row, "types");
    for i in 0..icons.len().max(names.len()) {
        if let Some(path) = icons.get(i).and_then(|s| icon_path(s)) {
            lower = lower.child(img(path).size(dp(20.)).flex_shrink_0());
            if !watched(eval, "tracked") {
                if let Some(name) = names.get(i) {
                    lower = lower.child(
                        text(name.clone(), 12.5, type_color(name))
                            .mr(dp(3.))
                            .flex_shrink_0(),
                    );
                }
            }
        } else if let Some(name) = names.get(i) {
            lower = lower.child(text(name.clone(), 13., type_color(name)).flex_shrink_0());
        }
    }
    let mutation = board_style::mutation::primary(tags);
    if mutation.is_some() && (!icons.is_empty() || !names.is_empty()) {
        lower = lower.child(divider().mx(dp(2.)));
    }
    if let Some(tag) = mutation {
        if let Some(path) = board_style::mutation::icon(tag) {
            lower = lower.child(img(path).size(dp(22.)).flex_shrink_0());
        }
        if let Some(name) = mutation_label(tag) {
            let col = tag["color"].as_str().and_then(hex_color).unwrap_or(GOLD);
            lower = lower.child(text(name.to_owned(), 12.5, col).flex_shrink_0());
        }
    }
    // At most two type icons and one mutation share the 375px second line.
    let available = if mutation.is_some() { 224. } else { 312. };
    lower = lower
        .child(div().flex_1())
        .children(watch_badge(eval, zoom, available));
    line()
        .w_full()
        .h(dp(60.))
        .flex_shrink_0()
        .gap(dp(10.))
        .child(face)
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .flex_1()
                .gap(dp(2.))
                .child(top)
                .child(lower),
        )
}

fn attribute_row(title: &'static str, done: bool, zoom: f32) -> Div {
    line().h(dp(26.)).gap(dp(7.)).child(
        line()
            .w(dp(42.))
            .gap(dp(2.))
            .flex_shrink_0()
            .child(text(title, 14., MUTED))
            .when(done, |d| d.child(watch::check(zoom))),
    )
}

// Both sizes of card use the same labels, colors and missing-value rules.
pub(super) fn nature_effects(row: &Value) -> impl Iterator<Item = (String, u32, bool)> + '_ {
    let tracked = watched(&row["watch_eval"], "tracked");
    let eval = &row["watch_eval"]["nature"];
    [
        ("nature_up", true, board_style::NATURE_UP, "match_by_up"),
        (
            "nature_down",
            false,
            board_style::NATURE_DOWN,
            "match_by_down",
        ),
    ]
    .into_iter()
    .filter_map(move |(key, up, color, flag)| {
        let name = row[key].as_str()?.trim();
        if matches!(name, "" | "—" | "-") {
            return None;
        }
        Some((
            board_style::nature_text(name, up),
            color,
            tracked && watched(eval, flag),
        ))
    })
}

fn nature_row(row: &Value, zoom: f32) -> Div {
    let eval = &row["watch_eval"];
    let mark = watch::list_nature(eval);
    let name_hit = watched(eval, "tracked") && watched(&eval["nature"], "match_by_name");
    let marked = |label, color, weight, hit| {
        let term = line()
            .h(dp(23.))
            .flex_shrink_0()
            .child(text(label, 15., color).font_weight(board_style::match_weight(weight, hit)));
        mark.field(term, hit, zoom)
    };
    attribute_row("性格", mark.tick() && !watch::full(eval), zoom)
        .child(marked(
            s(row, "nature"),
            LIGHT,
            FontWeight::SEMIBOLD,
            name_hit,
        ))
        .children(
            nature_effects(row)
                .map(|(label, color, hit)| marked(label, color, FontWeight::NORMAL, hit)),
        )
}

fn bonus_row(row: &Value, zoom: f32) -> Div {
    let eval = &row["watch_eval"];
    let done = watch::complete(eval, Group::Bonus);
    let matched = str_list(eval, "matched_bonus");
    let mut result = attribute_row("加成", done && !watch::full(eval), zoom);
    let bonuses = bonus_items(row);
    if bonuses.is_empty() {
        result = result.child(text("—", 14., MUTED));
    }
    let dense = bonuses.len() >= 3;
    let text_only = bonuses.len() > 3;
    for (name, value) in bonuses {
        let hit = watched(eval, "tracked") && matched.contains(&name);
        let mut chip = line()
            .h(dp(23.))
            .gap(dp(2.))
            .flex_shrink_0()
            .children(
                stat_icon(&name)
                    .filter(|_| !text_only)
                    .map(|p| img(p).size(dp(if dense { 17. } else { 19. }))),
            )
            .child(
                text(name, if text_only { 13. } else { 14. }, GOLD)
                    .font_weight(board_style::match_weight(FontWeight::NORMAL, hit)),
            );
        if let Some(value) = value {
            chip = chip.child(
                text(
                    format!("+{value}"),
                    if text_only { 13. } else { 14. },
                    0xffda8c,
                )
                .font_weight(board_style::match_weight(FontWeight::MEDIUM, hit)),
            );
        }
        result = result.child(watch::term(chip, hit, done, zoom));
    }
    result
}

// Leave at least 2px above and below a two-row grid in the 56px attribute area.
const MEDAL_GAP: f32 = 2.;
const MEDAL_CAPACITY: usize = 10;

fn visible_medals(total: usize) -> usize {
    if total > MEDAL_CAPACITY {
        MEDAL_CAPACITY - 1
    } else {
        total
    }
}

fn medal_grid(total: usize) -> (usize, f32) {
    match total {
        0..=3 => (total, 32.),
        4..=6 => (total.div_ceil(2), 25.),
        7..=8 => (4, 24.),
        _ => (5, 22.),
    }
}

pub(super) fn medal_face(row: &Value, index: usize, width: f32, height: f32) -> AnyElement {
    if let Some(path) = row["medals"][index].as_str().and_then(icon_path) {
        return img(path)
            .size(dp(width.min(height)))
            .flex_shrink_0()
            .into_any_element();
    }
    let name = row["medal_names"][index].as_str().unwrap_or("奖牌");
    let length = ((width / 10.0) as usize).clamp(1, 4);
    let label = name.chars().take(length).collect::<String>();
    line()
        .justify_center()
        .w(dp(width))
        .h(dp(height))
        .rounded(dp(5.))
        .bg(rgb_hsla(GOLD, 0.10))
        .child(text(
            label,
            if width < 38. || length == 4 { 10. } else { 12. },
            GOLD,
        ))
        .into_any_element()
}

fn medals(row: &Value, zoom: f32) -> Option<Div> {
    let original = medal_count(row);
    if original == 0 {
        return None;
    }
    let total = original.max(DEBUG_MEDALS.load(Ordering::Relaxed));
    let (cols, size) = medal_grid(total);
    let cap = visible_medals(total);
    let eval = &row["watch_eval"];
    let done = watch::complete(eval, Group::Medal);
    let mut items: Vec<AnyElement> = (0..cap)
        .map(|i| {
            let index = i % original;
            let hit = matched_medal(eval, &row["medal_names"][index]);
            let slot = line()
                .justify_center()
                .size(dp(size))
                .child(medal_face(row, index, size, size));
            watch::term(slot, hit, done, zoom).into_any_element()
        })
        .collect();
    if total > cap {
        items.push(
            line()
                .size(dp(size))
                .justify_center()
                .rounded(dp(6.))
                .bg(rgb_hsla(GOLD, 0.12))
                .child(text(format!("+{}", total - cap), 11., GOLD))
                .into_any_element(),
        );
    }
    let mut grid = div()
        .flex()
        .flex_col()
        .gap(dp(MEDAL_GAP))
        .items_center()
        .flex_shrink_0();
    let mut iter = items.into_iter().peekable();
    while iter.peek().is_some() {
        grid = grid.child(line().gap(dp(MEDAL_GAP)).children(iter.by_ref().take(cols)));
    }
    // Draw in the gutter, outside the ten medal slots.
    Some(grid.relative().when(done && !watch::full(eval), |d| {
        d.child(
            div()
                .absolute()
                .left(dp(-14.))
                .top_0()
                .child(watch::check(zoom)),
        )
    }))
}

fn attributes(row: &Value, zoom: f32) -> Div {
    line()
        .w_full()
        .h(dp(56.))
        .flex_shrink_0()
        .gap(dp(5.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(dp(3.))
                .overflow_hidden()
                .child(nature_row(row, zoom))
                .child(bonus_row(row, zoom)),
        )
        .children(medals(row, zoom))
}

fn metrics(row: &Value) -> Div {
    let medals = str_list(row, "medal_names");
    let (size_color, voice_color) = board_style::measurement_colors(&medals);
    let eval = &row["watch_eval"];
    let matches = str_list(eval, "matched_medals");
    let matched = |a, b| watched(eval, "tracked") && matches.iter().any(|m| m == a || m == b);
    let size_hit = matched("大块头", "小不点");
    let voice_hit = matched("婉转声", "粗嗓门");
    let mut rail = line()
        .w_full()
        .h(dp(36.))
        .flex_shrink_0()
        .rounded(dp(8.))
        .bg(rgb_hsla(0x060e1b, 0.54));
    for (i, (label, key)) in [("身高", "height"), ("体重", "weight"), ("嗓音", "voice")]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            rail = rail.child(divider());
        }
        let value = row[key].as_i64().map(|n| match key {
            "height" => format!("{:.2}m", n as f64 / 100.),
            "weight" => format!("{:.2}kg", n as f64 / 1000.),
            _ => n.to_string(),
        });
        let (accent, hit) = if key == "voice" {
            (voice_color, voice_hit)
        } else {
            (size_color, size_hit)
        };
        let mut cell = line()
            .w_full()
            .h(dp(21.))
            .gap(dp(3.))
            .overflow_hidden()
            .child(text(label, 12., MUTED));
        let size = if value.as_ref().is_some_and(|s| s.len() >= 8) {
            12.
        } else {
            13.5
        };
        cell = cell.child(
            text(
                value.clone().unwrap_or_else(|| "—".into()),
                size,
                accent.unwrap_or(LIGHT),
            )
            .font_weight(board_style::match_weight(
                FontWeight::MEDIUM,
                hit && value.is_some(),
            )),
        );
        if value.is_some() {
            let pct = pct_text(row, &format!("{key}_pct"));
            cell = cell.child(div().flex_1()).child(text(
                pct.clone().unwrap_or_else(|| "—".into()),
                13.,
                accent.unwrap_or(if pct.is_some() { 0x8bcaff } else { MUTED }),
            ));
        }
        let pct = row
            .get(format!("{key}_pct"))
            .unwrap_or(&Value::Null)
            .as_f64()
            .filter(|v| v.is_finite() && value.is_some());
        let bar = div()
            .w_full()
            .h(dp(2.))
            .rounded_full()
            .bg(rgb(0x223347))
            .when_some(pct, |bar, p| {
                bar.child(
                    div()
                        .h_full()
                        .rounded_full()
                        .w(gpui::relative((p as f32 * 0.01).clamp(0., 1.)))
                        .bg(rgb(accent.unwrap_or(0x578eba))),
                )
            });
        let segment = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .when(key == "weight", |d| d.flex_none().w(dp(163.)))
            .px(dp(8.))
            .gap(dp(2.))
            .child(cell)
            .child(bar);
        rail = rail.child(segment);
    }
    rail
}

// Content is invalidated by a new snapshot or display preferences. Rim ticks
// reuse GPUI's retained draw commands for images, text and the previous capture.
pub(super) struct Body {
    pub row: Value,
    pub extra: Value,
    pub nick: u32,
    pub reduced: bool,
}
impl Render for Body {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let zoom = f32::from(window.rem_size()) / 16.;
        let r = &self.row;
        let tags = r["mutation_tags"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .child(header(r, tags, self.nick, self.reduced, zoom))
            .child(
                div()
                    .w_full()
                    .my(dp(3.))
                    .h(dp(1.))
                    .bg(rgb_hsla(0xa8c4e5, 0.095)),
            )
            .child(attributes(r, zoom))
            .child(metrics(r).mt(dp(5.)))
            .when(!self.extra.is_null(), |d| {
                d.child(compact::mini_row(&self.extra, true, false, zoom).mt(dp(3.)))
            })
    }
}
impl Render for OverlayCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p(dp(fx::BLEED))
            .child(self.contents(window, cx))
    }
}
impl OverlayCard {
    fn contents(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // The one-line summary handles battle cards and both wild presentations.
        // For a wild list it renders only the newest arriving capture.
        if let Some(line_row) =
            minimal::display_row(&self.minimal, &self.mode, &self.row, &self.rows)
        {
            return minimal::render_line(line_row, self.layout.opacity);
        }
        if self.mode == "list" {
            if let Some(last) = self.last_move {
                let now = std::time::Instant::now();
                let moving = motion::step(
                    &mut self.list_motion,
                    now.duration_since(last).as_secs_f32().max(0.0001),
                );
                self.last_move = moving.then_some(now);
                if moving {
                    window.request_animation_frame();
                }
            }
            return self.render_list();
        }
        let r = &self.row;
        if r.is_null() {
            return div()
                .size_full()
                .rounded(dp(12.))
                .bg(rgb(0x0b1220))
                .border_1()
                .border_color(rgb(0x39536b))
                .font_family("Microsoft YaHei UI")
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(dp(8.))
                .child(text("洛克工具箱", 19., LIGHT).font_weight(FontWeight::BOLD))
                .child(text(
                    if self.fetched.starts_with("offline") {
                        "看板连接中…"
                    } else {
                        "等待战斗数据…"
                    },
                    14.,
                    MINT,
                ))
                .into_any_element();
        }

        let tags = r["mutation_tags"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let forced = DEBUG_MODE.lock().ok().and_then(|g| g.clone());
        let fx_kind = forced.as_deref().unwrap_or_else(|| fx_mode(tags));
        // The mutation alone controls the frame, regardless of watch matches.
        // Hidden and static cards never keep an animation timer alive.
        if !self.rim_pending
            && !self.reduce_motion
            && board_style::animated(fx_kind)
            && win::is_visible()
        {
            self.rim_pending = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(82))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.rim_pending = false;
                    if !this.reduce_motion && this.mode != "list" && win::is_visible() {
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        let phase = if self.reduce_motion {
            1.2
        } else {
            self.clock.elapsed().as_secs_f32() % 1800.
        };
        let dual = [
            r["types"][0].as_str().map(type_color).unwrap_or(0x72eacb),
            r["types"][1].as_str().map(type_color).unwrap_or(0xffb454),
        ];

        let body = self.body.get_or_insert_with(|| {
            cx.new(|_| Body {
                row: r.clone(),
                extra: self.extra.clone(),
                nick: nick_color_for_mode(fx_kind),
                reduced: self.reduce_motion,
            })
        });
        div()
            .size_full()
            .rounded(dp(12.))
            .relative()
            .opacity(self.layout.opacity)
            .text_color(rgb(LIGHT))
            .font_family("Microsoft YaHei UI")
            .child(fx::surface(fx_kind, dual, phase, self.layout.zoom))
            .px(dp(13.))
            .child(body.clone().cached(StyleRefinement::default().size_full()))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn nature_text_keeps_both_arrows_and_colors_on_partial_matches() {
        let row = json!({"nature_up":"魔防", "nature_down":"物攻",
            "watch_eval":{"tracked":true,"nature":{"match_by_up":true}}});
        assert_eq!(
            nature_effects(&row).collect::<Vec<_>>(),
            vec![
                ("魔防↑".to_owned(), board_style::NATURE_UP, true),
                ("物攻↓".to_owned(), board_style::NATURE_DOWN, false),
            ]
        );
        for empty in [Value::Null, json!(""), json!(" — "), json!("-")] {
            let neutral = json!({"nature_up":empty});
            assert_eq!(nature_effects(&neutral).count(), 0);
        }
    }

    #[test]
    fn medals_fit_their_rail_even_when_showing_overflow_count() {
        for total in 1..=67 {
            let (cols, size) = medal_grid(total);
            let shown = visible_medals(total);
            let slots = shown + usize::from(shown < total);
            assert_eq!(slots, total.min(MEDAL_CAPACITY));
            let rows = slots.div_ceil(cols);
            let width = cols as f32 * (size + MEDAL_GAP) - MEDAL_GAP;
            let height = rows as f32 * (size + MEDAL_GAP) - MEDAL_GAP;
            // Reserve 320px for the labels and three bonuses, plus the column gutter.
            assert!(
                width + 5. + 320. <= 470. - 2. * 13. && height + 4. <= 56.,
                "grid {total} exceeds allotted bounds"
            );
        }
    }
    #[test]
    fn medals_shrink_only_at_grid_breakpoints() {
        for count in 1..=3 {
            assert_eq!(medal_grid(count), (count, 32.));
        }
        for count in 4..=6 {
            assert_eq!(medal_grid(count), (count.div_ceil(2), 25.));
        }
        assert_eq!(medal_grid(7), (4, 24.));
        assert_eq!(medal_grid(8), (4, 24.));
        assert_eq!(medal_grid(9), (5, 22.));
        assert_eq!(medal_grid(10), (5, 22.));
        assert_eq!(visible_medals(10), 10);
        assert_eq!(visible_medals(11), 9);
    }

    #[test]
    fn marked_medals_use_the_individual_rule_even_for_size_and_voice() {
        let mut eval = json!({"tracked":true,"nature_matched_count":1,"nature_total":1,
            "bonus_total":0,"medal_matched_count":2,"medal_total":3,
            "matched_medals":["小不点","粗嗓门"]});
        assert!(watch::complete(&eval, Group::Nature));
        assert!(!watch::complete(&eval, Group::Bonus));
        assert!(!watch::complete(&eval, Group::Medal));
        assert!(matched_medal(&eval, &json!("小不点")));
        assert!(matched_medal(&eval, &json!("粗嗓门")));
        assert!(!matched_medal(&eval, &json!("完美无瑕")));
        eval["tracked"] = json!(false);
        assert!(!matched_medal(&eval, &json!("小不点")));
        assert!(watch_badge(&eval, 1., 224.).is_none());
    }
}
