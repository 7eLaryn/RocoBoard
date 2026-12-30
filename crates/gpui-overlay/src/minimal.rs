//! Slim one-line overlay for both battle prompts and wild captures.
use super::card::{divider, line, medal_face, text, GOLD, MINT, MUTED};
use super::*;
use gpui::{AnyElement, Div, FontWeight};

/// Height of the slim pill. Width is content-fitted for every row: actual
/// name, nature icons, bonuses, and all medals. There is no trailing placeholder.
pub(super) const LINE_HEIGHT: f32 = 42.;
const ROOT_GAP: f32 = 6.;
const ROOT_PADDING: f32 = 10.;
const STATUS_DOT_SIZE: f32 = 6.;
const AVATAR_SIZE: f32 = 27.;
const NAME_FONT_SIZE: f32 = 15.;
const NAME_INLINE_GAP: f32 = 4.;
const MUTATION_SIZE: f32 = 17.;
const NATURE_FACE_SIZE: f32 = 21.;
const NATURE_INLINE_GAP: f32 = 1.;
const NATURE_ARROW_SIZE: f32 = 13.;
const NATURE_TOKENS_GAP: f32 = 4.;
const BONUS_ICON_SIZE: f32 = 16.;
const BONUS_FONT_SIZE: f32 = 12.;
const BONUS_INLINE_GAP: f32 = 2.;
const BONUS_TOKENS_GAP: f32 = 5.;
const MEDAL_FACE_SIZE: f32 = 18.;
const MEDAL_TOKEN_GAP: f32 = 2.;
const SECTION_GAP: f32 = 6.;
const DIVIDER_WIDTH: f32 = 1.;
/// Small safety margin so font rounding cannot clip the last glyph.
const WIDTH_SAFETY: f32 = 6.;

/// The line mode covers a normal battle card, an ordinary wild capture, and
/// the wild capture list. A list collapses to its newest capture (rows are
/// appended in arrival order), so consecutive captures never grow past one line.
pub(super) fn display_row<'a>(
    setting: &str,
    mode: &str,
    row: &'a Value,
    rows: &'a [Value],
) -> Option<&'a Value> {
    if setting != "line" {
        return None;
    }
    match mode {
        "standard" => row.is_object().then_some(row),
        "list" => rows.last().filter(|row| row.is_object()),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NatureBadge {
    pub name: String,
    pub up: bool,
}

pub(super) fn nature_badges(row: &Value) -> Vec<NatureBadge> {
    [("nature_up", true), ("nature_down", false)]
        .into_iter()
        .filter_map(|(key, up)| {
            let name = row.get(key).and_then(Value::as_str)?.trim();
            if matches!(name, "" | "—" | "-") {
                return None;
            }
            Some(NatureBadge {
                name: name.to_owned(),
                up,
            })
        })
        .collect()
}

fn estimated_text_width(value: &str, font_size: f32) -> f32 {
    value
        .chars()
        .map(|c| {
            if c.is_ascii() {
                font_size * 0.65
            } else {
                font_size
            }
        })
        .sum()
}

fn medal_tail_width(total: usize) -> f32 {
    if total == 0 {
        return 0.;
    }
    let faces = total as f32 * MEDAL_FACE_SIZE;
    let gaps = total.saturating_sub(1) as f32 * MEDAL_TOKEN_GAP;
    DIVIDER_WIDTH + SECTION_GAP + faces + gaps
}

fn nature_group_width(count: usize) -> f32 {
    if count == 0 {
        return 0.;
    }
    let token = NATURE_FACE_SIZE + NATURE_INLINE_GAP + NATURE_ARROW_SIZE;
    let tokens = count as f32 * token + count.saturating_sub(1) as f32 * NATURE_TOKENS_GAP;
    DIVIDER_WIDTH + SECTION_GAP + tokens
}

fn bonus_group_width(items: &[(String, Option<i64>)]) -> f32 {
    if items.is_empty() {
        return 0.;
    }
    let tokens: f32 = items
        .iter()
        .map(|(_, value)| {
            value.map_or(BONUS_ICON_SIZE, |number| {
                BONUS_ICON_SIZE
                    + BONUS_INLINE_GAP
                    + estimated_text_width(&number.to_string(), BONUS_FONT_SIZE)
            })
        })
        .sum();
    DIVIDER_WIDTH + SECTION_GAP + tokens + items.len().saturating_sub(1) as f32 * BONUS_TOKENS_GAP
}

/// Width follows actual content: fewer medals produce a shorter pill instead of
/// a trailing hole, while four or more medals widen it just enough to show all.
pub(super) fn line_width(row: &Value) -> f32 {
    let tags = row["mutation_tags"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let species = s(row, "species");
    let has_mutation = board_style::mutation::primary(tags).is_some();
    let name = estimated_text_width(&species, NAME_FONT_SIZE)
        + if has_mutation {
            NAME_INLINE_GAP + MUTATION_SIZE
        } else {
            0.
        };

    let mut children = 3usize; // status dot, avatar, name
    let mut content = STATUS_DOT_SIZE + AVATAR_SIZE + name;
    let nature = nature_badges(row).len();
    if nature > 0 {
        children += 1;
        content += nature_group_width(nature);
    }
    let bonuses = bonus_items(row);
    if !bonuses.is_empty() {
        children += 1;
        content += bonus_group_width(&bonuses);
    }
    let medals = medal_count(row);
    if medals > 0 {
        children += 1;
        content += medal_tail_width(medals);
    }
    let gaps = children.saturating_sub(1) as f32 * ROOT_GAP;
    (ROOT_PADDING * 2. + content + gaps + WIDTH_SAFETY).ceil()
}

fn state_color(row: &Value) -> u32 {
    match row.get("pet_state").and_then(Value::as_str) {
        Some("fighting") => 0x87c9ff,
        Some("shield_broken") => GOLD,
        Some("caught") => MINT,
        _ => MUTED,
    }
}

fn fallback_stat(name: &str, color: u32) -> Div {
    let short = match name {
        "生命" => "生",
        "物攻" => "攻",
        "物防" | "防御" => "防",
        "魔攻" => "魔",
        "魔防" => "抗",
        "速度" => "速",
        _ => "·",
    };
    text(short, BONUS_FONT_SIZE, color).font_weight(FontWeight::BOLD)
}

/// A nature modifier is only its ability icon followed by a green ↑ or red ↓.
fn nature_token(badge: &NatureBadge) -> AnyElement {
    let color = if badge.up {
        board_style::NATURE_UP
    } else {
        board_style::NATURE_DOWN
    };
    let face = stat_icon(&badge.name)
        .map(|path| img(path).size(dp(15.)).into_any_element())
        .unwrap_or_else(|| fallback_stat(&badge.name, 0xf2f6ff).into_any_element());
    line()
        .flex_shrink_0()
        .gap(dp(NATURE_INLINE_GAP))
        .child(
            div()
                .size(dp(NATURE_FACE_SIZE))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb_hsla(color, 0.16))
                .border(dp(1.2))
                .border_color(rgb_hsla(color, 0.9))
                .child(face),
        )
        .child(
            text(if badge.up { "↑" } else { "↓" }, NATURE_ARROW_SIZE, color)
                .font_weight(FontWeight::BOLD),
        )
        .into_any_element()
}

/// One bonus is its stat icon followed by the numeric value (no stat name).
fn bonus_token(name: &str, value: Option<i64>) -> AnyElement {
    let mut token = line().h(dp(24.)).flex_shrink_0().gap(dp(BONUS_INLINE_GAP));
    if let Some(path) = stat_icon(name) {
        token = token.child(img(path).size(dp(BONUS_ICON_SIZE)).flex_shrink_0());
    } else {
        token = token.child(fallback_stat(name, GOLD).flex_shrink_0());
    }
    if let Some(value) = value {
        token = token.child(text(value.to_string(), BONUS_FONT_SIZE, 0xc1d9fb));
    }
    token.into_any_element()
}

fn section(tokens: Vec<AnyElement>, gap: f32) -> AnyElement {
    line()
        .flex_shrink_0()
        .gap(dp(SECTION_GAP))
        .child(divider())
        .child(line().flex_shrink_0().gap(dp(gap)).children(tokens))
        .into_any_element()
}

/// One-line summary for battle and wild captures: state dot, avatar, species
/// (with mutation icon), nature icons/arrows, bonus icons/values, and every
/// medal icon in its original order without an ellipsis or count limit.
pub(super) fn render_line(row: &Value, opacity: f32) -> AnyElement {
    let tags = row["mutation_tags"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let nick = nick_color_for_mode(fx_mode(tags));
    let status = state_color(row);
    let species = s(row, "species");
    let avatar = row["head_icon"]
        .as_str()
        .and_then(icon_path)
        .map(|path| {
            img(path)
                .size(dp(AVATAR_SIZE))
                .flex_shrink_0()
                .into_any_element()
        })
        .unwrap_or_else(|| {
            text(species.chars().next().unwrap_or('·').to_string(), 17., nick)
                .w(dp(AVATAR_SIZE))
                .text_center()
                .flex_shrink_0()
                .into_any_element()
        });
    let mutation = board_style::mutation::primary(tags)
        .and_then(board_style::mutation::icon)
        .map(|path| {
            img(path)
                .size(dp(MUTATION_SIZE))
                .flex_shrink_0()
                .into_any_element()
        });

    let nature_icons: Vec<AnyElement> = nature_badges(row).iter().map(nature_token).collect();
    let nature_group = (!nature_icons.is_empty()).then(|| section(nature_icons, NATURE_TOKENS_GAP));

    let bonuses: Vec<AnyElement> = bonus_items(row)
        .iter()
        .map(|(name, value)| bonus_token(name, *value))
        .collect();
    let bonus_group = (!bonuses.is_empty()).then(|| section(bonuses, BONUS_TOKENS_GAP));

    let total_medals = medal_count(row);
    let medal_tokens: Vec<AnyElement> = (0..total_medals)
        .map(|index| medal_face(row, index, MEDAL_FACE_SIZE, MEDAL_FACE_SIZE))
        .collect();
    let medal_group = (!medal_tokens.is_empty()).then(|| section(medal_tokens, MEDAL_TOKEN_GAP));

    line()
        .size_full()
        .gap(dp(ROOT_GAP))
        .px(dp(ROOT_PADDING))
        .rounded(dp(LINE_HEIGHT / 2.))
        .bg(linear_gradient(
            100.,
            linear_color_stop(rgb(0x14263a), 0.),
            linear_color_stop(rgb(0x0b1728), 1.),
        ))
        .border(dp(1.2))
        .border_color(rgb_hsla(status, 0.62))
        .shadow(vec![gpui::BoxShadow::new(
            px(0.),
            px(0.),
            rgb_hsla(0x3aa7d8, 0.22),
        )
        .blur_radius(px(5.))])
        .opacity(opacity)
        .overflow_hidden()
        .font_family("Microsoft YaHei UI")
        .child(
            div()
                .size(dp(STATUS_DOT_SIZE))
                .rounded_full()
                .bg(rgb(status))
                .flex_shrink_0(),
        )
        .child(avatar)
        .child(
            line()
                .min_w_0()
                .gap(dp(NAME_INLINE_GAP))
                .overflow_hidden()
                .child(
                    text(species, NAME_FONT_SIZE, nick)
                        .font_weight(FontWeight::SEMIBOLD)
                        .min_w_0()
                        .truncate(),
                )
                .children(mutation),
        )
        .children(nature_group)
        .children(bonus_group)
        .children(medal_group)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn line_mode_covers_battles_and_single_wild_cards_but_not_other_modes() {
        let battle = json!({"id":"battle","battle_kind":"dice"});
        let wild = json!({"id":"wild","battle_kind":"outside","outside_capture":true});
        assert_eq!(display_row("line", "standard", &battle, &[]), Some(&battle));
        assert_eq!(display_row("line", "standard", &wild, &[]), Some(&wild));
        assert_eq!(display_row("off", "standard", &battle, &[]), None);
        assert_eq!(display_row("unknown", "standard", &wild, &[]), None);
        assert_eq!(display_row("line", "standard", &Value::Null, &[]), None);
        assert_eq!(display_row("line", "hidden", &battle, &[]), None);
        assert_eq!(display_row("line", "list", &Value::Null, &[]), None);
    }

    #[test]
    fn line_mode_list_collapses_to_the_newest_arriving_wild_capture() {
        let old = json!({"id":"wild-old","capture_seq":1});
        let new = json!({"id":"wild-new","capture_seq":2});
        let rows = [old, new.clone()];
        assert_eq!(display_row("line", "list", &Value::Null, &rows), Some(&new));
        assert_eq!(display_row("off", "list", &Value::Null, &rows), None);
    }

    #[test]
    fn nature_shows_only_valid_up_down_stat_icons() {
        let row = json!({"nature":"调皮","nature_up":"物攻","nature_down":"魔防","species":"乐乐鲨","level":43});
        assert_eq!(
            nature_badges(&row),
            vec![
                NatureBadge {
                    name: "物攻".into(),
                    up: true
                },
                NatureBadge {
                    name: "魔防".into(),
                    up: false
                },
            ]
        );
        assert!(
            nature_badges(&json!({"nature":"坦率","nature_up":"—","nature_down":""})).is_empty()
        );
        assert_eq!(
            nature_badges(&json!({"nature_up":" 速度 ", "nature_down":null})),
            vec![NatureBadge {
                name: "速度".into(),
                up: true
            }]
        );
    }

    #[test]
    fn width_has_no_placeholder_and_grows_with_actual_content() {
        let bare = json!({"species":"乐乐鲨"});
        let base = line_width(&bare);
        assert_eq!(base, 116.);

        // Each medal contributes its real face plus the normal gap before its section.
        let with_medals = |total: usize| {
            let mut row = bare.clone();
            row["medals"] = json!(vec!["m"; total]);
            row["medal_names"] = json!(vec!["奖牌"; total]);
            line_width(&row)
        };
        assert_eq!(with_medals(0), base);
        assert_eq!(with_medals(1), base + 31.);
        assert_eq!(with_medals(3), base + 71.);
        for total in 4..=16 {
            let tail = medal_tail_width(total);
            assert!(tail >= total as f32 * MEDAL_FACE_SIZE);
            assert_eq!(with_medals(total), base + ROOT_GAP + tail);
            assert_eq!(with_medals(total) - with_medals(total - 1), 20.);
        }
        assert_eq!(with_medals(5), base + 6. + 105.);
        assert_eq!(with_medals(10), base + 6. + 205.);

        // Nature and bonus sections only count when those values actually exist.
        let mut rich = bare.clone();
        rich["nature_up"] = json!("物攻");
        rich["nature_down"] = json!("魔防");
        let with_nature = line_width(&rich);
        assert_eq!(with_nature, base + ROOT_GAP + nature_group_width(2));
        rich["bonus"] = json!(["物攻", "生命", "魔攻"]);
        rich["bonus_vals"] = json!({"物攻":8,"生命":8,"魔攻":9});
        let with_bonus = line_width(&rich);
        assert_eq!(
            with_bonus,
            (with_nature + ROOT_GAP + bonus_group_width(&bonus_items(&rich))).ceil()
        );
        assert!(with_bonus > with_nature);
    }

    #[test]
    fn rich_three_character_row_is_compact_and_all_medals_fit_their_measured_tail() {
        let mut row = json!({
            "species":"乐乐鲨",
            "mutation_tags":[{"key":"fantastic","name":"奇异","exact":true}],
            "nature_up":"物攻","nature_down":"魔防",
            "bonus":["物攻","生命","魔攻"],"bonus_vals":{"物攻":8,"生命":8,"魔攻":9},
            "medals":["m1"],"medal_names":["奖牌一"]
        });
        let one = line_width(&row);
        assert_eq!(one, 356.);
        assert!(one > LINE_HEIGHT * 8.);
        assert!(one < board_style::placement::CARD_WIDTH - 100.);
        row["medals"] = json!(["m1", "m2", "m3", "m4", "m5"]);
        row["medal_names"] = json!(["一", "二", "三", "四", "五"]);
        let five = line_width(&row);
        assert_eq!(five, one + 4. * 20.);
        assert!(five >= medal_tail_width(5));
    }
}
