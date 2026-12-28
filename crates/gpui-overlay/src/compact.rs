//! Fixed columns for the animated six-row list and previous-battle strip.
use super::card::{
    divider, line, matched_medal, medal_face, nature_effects, text, watched, GOLD, LIGHT, MINT,
    MUTED,
};
use super::*;
use board_style::watch::{self, Group};
use gpui::{AnyElement, Div, FontWeight};

const PADDING: f32 = 4.;
const COLUMN_GAP: f32 = 1.;
const CHECK_SLOT: f32 = 10.;
const CHECK_ZOOM: f32 = 0.75;
const CHIP_GAP: f32 = 2.;
const NATURE_SIZE: f32 = 13.;
const NATURE_NAME: f32 = 30.;
const NATURE_EFFECT: f32 = 43.;
const NATURE_WIDTH: f32 = NATURE_NAME + 2. * (CHIP_GAP + NATURE_EFFECT);
const BONUS_SLOT: f32 = 32.;
const MEDAL_GAP: f32 = 1.;
const MEDAL_MIN: f32 = 14.;
const MEDAL_MAX: f32 = 21.;

fn title_width(previous: bool) -> f32 {
    // A three-character name fits beside one mutation, even with the
    // previous-capture label. Spend the freed width on one extra medal.
    if previous {
        95.
    } else {
        96.
    }
}

fn bonus_width(count: usize) -> f32 {
    count.clamp(1, 3) as f32 * (BONUS_SLOT + CHIP_GAP) - CHIP_GAP
}

fn medal_space(previous: bool, bonuses: usize) -> f32 {
    let row = if previous {
        470. - 2. * 13.
    } else {
        motion::ROW_WIDTH
    };
    // The nature mark occupies the tail of the title. Reserve the other two
    // ticks here so all three can be visible without taking a medal slot.
    row - 2. * PADDING
        - 4. * COLUMN_GAP
        - 2. * CHECK_SLOT
        - 3.
        - title_width(previous)
        - NATURE_WIDTH
        - bonus_width(bonuses)
}

fn bonus_chip(name: &str, value: Option<i64>, hit: bool, done: bool, zoom: f32) -> Div {
    let mut chip = line()
        .justify_center()
        .gap(dp(1.))
        .w(dp(BONUS_SLOT))
        .h(dp(22.))
        .flex_shrink_0();
    if let Some(icon) = stat_icon(name) {
        chip = chip.child(img(icon).size(dp(16.)).flex_shrink_0());
    } else {
        let short = match name {
            "生命" => "生",
            "物攻" => "攻",
            "物防" | "防御" => "防",
            "魔攻" => "魔",
            "魔防" => "抗",
            "速度" => "速",
            _ => "·",
        };
        chip = chip.child(text(short, 12., LIGHT));
    }
    let chip = chip.when_some(value, |d, number| {
        d.child(
            text(number.to_string(), 12., 0xc1d9fb)
                .font_weight(board_style::match_weight(FontWeight::MEDIUM, hit)),
        )
    });
    watch::term(chip, hit, done, zoom)
}

// Reserve the actual counter width before distributing space among the icons.
fn medal_slots(total: usize, available: f32) -> (usize, f32, f32) {
    let fits = |width: f32| ((width + MEDAL_GAP) / (MEDAL_MIN + MEDAL_GAP)) as usize;
    let (shown, counter) = if total <= fits(available) {
        (total, 0.)
    } else {
        let mut counter = 16.;
        let mut shown = fits(available - counter - MEDAL_GAP);
        if total - shown >= 10 {
            counter = 23.;
            shown = fits(available - counter - MEDAL_GAP);
        }
        (shown, counter)
    };
    let gaps = shown.saturating_sub(1) + usize::from(counter > 0.);
    let size = (available - counter - MEDAL_GAP * gaps as f32) / shown.max(1) as f32;
    (shown, size.min(MEDAL_MAX), counter)
}

fn compact_check(zoom: f32) -> Div {
    watch::check(zoom * CHECK_ZOOM)
}

pub(super) fn mini_row(row: &Value, previous: bool, latest: bool, zoom: f32) -> Div {
    let tags = row["mutation_tags"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let eval = &row["watch_eval"];
    let tracked = watched(eval, "tracked");
    let full = watch::full(eval);
    let nature_mark = watch::list_nature(eval);
    let nature_done = nature_mark.tick();
    let bonus_done = watch::complete(eval, Group::Bonus);
    let medal_done = watch::complete(eval, Group::Medal);
    let name_hit = tracked && watched(&eval["nature"], "match_by_name");
    let nick = nick_color_for_mode(fx_mode(tags));
    let items = bonus_items(row);
    let total = medal_count(row);
    let (shown, size, counter) = medal_slots(total, medal_space(previous, items.len()));
    let title_space = title_width(previous) - if nature_done { CHECK_SLOT } else { 0. };
    let label_space = title_space - 2. - if previous { 24. } else { 23. };
    let mut title = line()
        .w(dp(title_space))
        .flex_shrink_0()
        .gap(dp(2.))
        .overflow_hidden();
    if previous {
        title = title.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .w(dp(24.))
                .flex_shrink_0()
                .child(
                    text("上场", if full { 10. } else { 12. }, MINT)
                        .when(full, |d| d.h(dp(14.)))
                        .font_weight(FontWeight::MEDIUM),
                )
                .when(full, |d| d.child(watch::full_mark(12. * zoom))),
        );
    } else {
        let avatar = row["head_icon"].as_str().and_then(icon_path);
        title = title.child(
            line()
                .size(dp(23.))
                .flex_shrink_0()
                .justify_center()
                .when_some(avatar, |d, path| d.child(img(path).size(dp(23.)))),
        );
    }
    let mutation = board_style::mutation::primary(tags);
    let name = s(row, "species");
    let font_size = if mutation.is_some() && name.chars().count() > 3 {
        12.
    } else if nature_done {
        13.
    } else {
        15.
    };
    let mut label = line().gap(dp(2.)).w(dp(label_space)).flex_shrink_0().child(
        text(name, font_size, nick)
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::SEMIBOLD),
    );
    if let Some(t) = mutation {
        if let Some(icon) = board_style::mutation::icon(t) {
            label = label.child(img(icon).size(dp(16.)).flex_shrink_0());
        } else if let Some(name) = mutation_label(t) {
            label = label
                .child(text(name.chars().take(2).collect::<String>(), 10., GOLD).flex_shrink_0());
        }
    }

    title = title.child(label);
    let title = line()
        .w(dp(title_width(previous)))
        .flex_shrink_0()
        .child(title)
        .when(nature_done, |d| d.child(compact_check(zoom)));

    let nature_term = |label, color, width, hit| {
        let chip = line()
            .justify_center()
            .w(dp(width))
            .h(dp(22.))
            .flex_shrink_0()
            .child(text(label, NATURE_SIZE, color).truncate());
        nature_mark.field(chip, hit, zoom)
    };
    let effects = line()
        .w(dp(NATURE_WIDTH))
        .flex_shrink_0()
        .gap(dp(CHIP_GAP))
        .child(nature_term(
            s(row, "nature"),
            0xc9d7e8,
            NATURE_NAME,
            name_hit,
        ))
        .children(
            nature_effects(row)
                .map(|(label, color, hit)| nature_term(label, color, NATURE_EFFECT, hit)),
        );

    let mut bonuses = line()
        .w(dp(bonus_width(items.len())))
        .flex_shrink_0()
        .gap(dp(CHIP_GAP));
    if items.is_empty() {
        bonuses = bonuses.child(text("—", 12., MUTED));
    }
    for (name, value) in items.iter().take(if items.len() > 3 { 2 } else { 3 }) {
        let hit = tracked
            && eval["matched_bonus"]
                .as_array()
                .is_some_and(|v| v.iter().any(|n| n == name.as_str()));
        bonuses = bonuses.child(bonus_chip(name, *value, hit, bonus_done, zoom));
    }

    if items.len() > 3 {
        bonuses = bonuses.child(text(format!("+{}项", items.len() - 2), 11., MUTED));
    }
    let mut medals = line()
        .min_w_0()
        .flex_1()
        .gap(dp(MEDAL_GAP))
        .justify_end()
        .overflow_hidden()
        .when(medal_done && !full, |d| d.child(compact_check(zoom)));
    for i in 0..shown {
        let matched = matched_medal(eval, &row["medal_names"][i]);
        let slot = line()
            .w(dp(size))
            .h(dp(25.))
            .flex_shrink_0()
            .justify_center()
            .child(medal_face(row, i, size.min(20.), size.min(20.)));
        medals = medals.child(watch::term(slot, matched, medal_done, zoom));
    }
    if total > shown {
        medals = medals.child(
            text(format!("+{}", total - shown), 10., GOLD)
                .w(dp(counter))
                .text_center()
                .flex_shrink_0(),
        );
    }

    let (bg, end) = if latest {
        (0x133c40, 0x112631)
    } else if previous {
        (0x1a2d40, 0x132337)
    } else {
        (0x152236, 0x101b2c)
    };
    line()
        .w_full()
        .h(dp(motion::ROW_HEIGHT))
        .flex_shrink_0()
        .gap(dp(COLUMN_GAP))
        .px(dp(PADDING))
        .overflow_hidden()
        .rounded(dp(7.))
        .bg(linear_gradient(
            95.,
            linear_color_stop(rgb(bg), 0.),
            linear_color_stop(rgb(end), 1.),
        ))
        .border_1()
        .border_color(gpui::transparent_black())
        .relative()
        .when(latest && !full, |d| {
            d.child(
                div()
                    .absolute()
                    .left(dp(0.))
                    .top(dp(6.))
                    .w(dp(2.))
                    .h(dp(15.))
                    .rounded_full()
                    .bg(rgb(MINT)),
            )
        })
        .child(title)
        .child(effects)
        .child(
            line()
                .w(dp(CHECK_SLOT))
                .flex_shrink_0()
                .justify_center()
                .child(if bonus_done && !full {
                    compact_check(zoom)
                } else {
                    divider()
                }),
        )
        .child(bonuses)
        .child(medals)
        .when(!previous, |d| d.children(watch::list_frame(eval, 7., zoom)))
}

// Keep newest captures anchored to the bottom without painting over the game
// in the unused region above a sparse list.
fn panel_top(rows: &[motion::MovingRow]) -> f32 {
    (rows
        .iter()
        .map(|m| m.y.min(m.target_y))
        .fold(motion::LIST_HEIGHT, f32::min)
        - motion::PAD)
        .max(0.)
}

impl OverlayCard {
    pub(super) fn render_list(&self) -> AnyElement {
        let mut layers = Vec::new();
        let top = panel_top(&self.list_motion);
        layers.push(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(dp(top))
                .bottom_0()
                .rounded(dp(12.))
                .bg(rgb_hsla(0x0b1220, 0.98))
                .border(dp(1.8))
                .border_color(rgb(0x6186a6))
                .shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(0.), rgb_hsla(0x5fb7ff, 0.24))
                        .blur_radius(px(4. * self.layout.zoom)),
                    gpui::BoxShadow::new(px(0.), px(0.), rgb_hsla(0x5fb7ff, 0.16))
                        .blur_radius(px(4. * self.layout.zoom))
                        .inset(),
                ])
                .into_any_element(),
        );
        for m in &self.list_motion {
            if m.opacity <= 0.001 {
                continue;
            }
            let latest = !m.removing && m.target_y == motion::slot_top(0, 1);
            layers.push(
                div()
                    .absolute()
                    .left(dp(motion::PAD))
                    .top(dp(m.y))
                    .w(dp(motion::ROW_WIDTH))
                    .h(dp((motion::LIST_HEIGHT - m.y).clamp(0., motion::ROW_HEIGHT)))
                    .overflow_hidden()
                    .opacity(m.opacity.clamp(0., 1.))
                    .child(mini_row(&m.row, false, latest, self.layout.zoom))
                    .into_any_element(),
            );
        }
        div()
            .relative()
            .size_full()
            .font_family("Microsoft YaHei UI")
            .opacity(self.layout.opacity * motion::panel_fade(&self.list_motion))
            .children(layers)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn background_only_covers_active_slots() {
        let two = motion::initial(&[json!({"id":"a"}), json!({"id":"b"})]);
        assert_eq!(panel_top(&two), 124.);
        let six = motion::initial(&[const { Value::Null }; 6]);
        assert_eq!(panel_top(&six), 0.);
    }

    #[test]
    fn checked_groups_and_green_rim_keep_the_medal_capacity() {
        const {
            assert!(12. * CHECK_ZOOM + MEDAL_GAP <= CHECK_SLOT);
        }
        for previous in [false, true] {
            let prefix = if previous { 24. } else { 23. };
            let title = title_width(previous) - prefix - CHECK_SLOT - 2.;
            assert!(title >= 3. * 13. + 2. + 16.);
            let available = medal_space(previous, 3);
            let capacity = if previous { 6 } else { 7 };
            let (count, _, counter) = medal_slots(capacity, available);
            assert_eq!(count, capacity);
            assert_eq!(counter, 0.);
        }
    }

    #[test]
    fn full_nature_labels_leave_room_for_three_max_bonuses_and_medals() {
        for previous in [false, true] {
            for count in 0..=6 {
                let width = medal_space(previous, count);
                assert!(width >= 94.);
                for total in 0..=67 {
                    let (shown, size, counter) = medal_slots(total, width);
                    assert!(shown <= total);
                    assert_eq!(shown < total, counter > 0.);
                    assert!((MEDAL_MIN..=MEDAL_MAX).contains(&size));
                    if total <= 3 {
                        assert_eq!(size, MEDAL_MAX);
                    }
                    let gaps = shown.saturating_sub(1) + usize::from(counter > 0.);
                    assert!(
                        shown as f32 * size + gaps as f32 * MEDAL_GAP + counter <= width + 0.01
                    );
                }
            }
        }
        assert_eq!(medal_slots(7, medal_space(false, 3)).0, 7);
        assert_eq!(medal_slots(6, medal_space(true, 3)).0, 6);
        assert_eq!(medal_slots(9, medal_space(false, 3)).0, 6);
        assert_eq!(medal_slots(9, medal_space(true, 3)).0, 5);
    }
}
