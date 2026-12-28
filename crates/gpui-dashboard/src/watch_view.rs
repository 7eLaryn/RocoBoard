//! Group completion and individual watch matches in the dashboard.
use super::*;
use board_style::watch::{self, Group};

pub fn tracked(e: &Value) -> bool {
    e.get("tracked").and_then(Value::as_bool).unwrap_or(false)
}
pub fn matched_bonus(e: &Value, name: &str) -> bool {
    tracked(e)
        && e.get("matched_bonus")
            .and_then(Value::as_array)
            .map(|a| a.iter().any(|x| x.as_str() == Some(name)))
            .unwrap_or(false)
}
pub fn matched_medal(e: &Value, name: &str) -> bool {
    tracked(e)
        && e.get("matched_medals")
            .and_then(Value::as_array)
            .map(|a| a.iter().any(|x| x.as_str() == Some(name)))
            .unwrap_or(false)
}
pub fn nature_flag(e: &Value, key: &str) -> bool {
    tracked(e)
        && e.get("nature")
            .and_then(|n| n.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

pub(super) fn nature_stat(value: &Value) -> Option<&str> {
    let stat = value.as_str()?.trim();
    (!matches!(stat, "" | "-" | "—")).then_some(stat)
}

pub(super) fn nature_term(name: &str, up: bool) -> gpui::Div {
    let color = if up {
        board_style::NATURE_UP
    } else {
        board_style::NATURE_DOWN
    };
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_color(rgb(color))
        .child(board_style::nature_text(name, up))
}

pub(super) fn group_title(title: &'static str, done: bool, z: f32) -> gpui::Div {
    // Reserve the tick even when hidden, so adjacent values stay aligned.
    div()
        .w(px(36. * z))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(z))
        .text_size(px(12. * z))
        .text_color(rgb(C_MUTED))
        .child(title)
        .when(done, |d| d.child(watch::check(z * 0.9)))
}

// The server's missing-condition summary carries the desired attributes only
// in this text form. Keep unknown formats and exact-name-only requests intact.
fn missing_nature(text: &str) -> Option<(&str, &str, &str)> {
    let (prefix, constraints) = text.strip_prefix("性格·")?.split_once('加')?;
    let (up, down) = constraints.split_once('减')?;
    if up.is_empty() || down.is_empty() {
        return None;
    }
    Some((prefix, up, down))
}

fn missing_condition(text: &str, e: &Value) -> gpui::Div {
    let Some((prefix, up, down)) = missing_nature(text) else {
        return div().child(text.to_owned());
    };
    let mut result = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1()
        .child(format!("性格·{prefix}"));
    for (alternatives, rising, flag) in [(up, true, "match_by_up"), (down, false, "match_by_down")]
    {
        if matches!(alternatives, "任意" | "不限") || nature_flag(e, flag) {
            continue;
        }
        for (index, stat) in alternatives.split('/').enumerate() {
            if index > 0 {
                result = result.child("/");
            }
            result = result.child(nature_term(stat, rising));
        }
    }
    result
}

pub fn detail_section(row: &Value) -> Option<gpui::AnyElement> {
    let e = row.get("watch_eval")?;
    if !tracked(e) {
        return None;
    }
    let mut groups = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .text_size(px(13.))
        .text_color(rgb(C_FG));
    let group = |title, done| {
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1p5()
            .child(group_title(title, done && !watch::full(e), 1.))
    };
    let n = &e["nature"];
    if b(n, "required") {
        let mark = watch::nature(e);
        let field = |text: gpui::Div, flag| {
            mark.field(
                text.flex().items_center().h(px(23.)),
                nature_flag(e, flag),
                1.,
            )
        };
        let active = nature_stat(&n["actual_name"]).unwrap_or("—");
        let mut nature = group("性格", mark.tick())
            .child(field(div().child(active.to_owned()), "match_by_name"));
        for (key, up, flag) in [
            ("actual_up", true, "match_by_up"),
            ("actual_down", false, "match_by_down"),
        ] {
            if let Some(name) = nature_stat(&n[key]) {
                nature = nature.child(field(nature_term(name, up), flag));
            }
        }
        groups = groups.child(nature);
    }
    for (title, key, kind) in [
        ("加成", "bonuses", Group::Bonus),
        ("奖牌", "medals", Group::Medal),
    ] {
        let Some(items) = e[key].as_array().filter(|items| !items.is_empty()) else {
            continue;
        };
        let done = watch::complete(e, kind);
        groups = groups.child(group(title, done).children(items.iter().filter_map(|item| {
            let name = item["name"].as_str()?;
            let hit = b(item, "matched");
            Some(watch::term(
                div()
                    .flex()
                    .items_center()
                    .h(px(23.))
                    .text_color(rgb(0x9fb1c5))
                    .child(name.to_owned()),
                hit,
                done,
                1.,
            ))
        })));
    }
    let mut content = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(groups)
        .children(watch::summary(e, &icons_root(), 1., 320.));
    // The expanded drawer remains a readable key for missing symbols.
    if let Some(items) = e["missing"]
        .as_array()
        .filter(|items| !items.is_empty() && !b(e, "full"))
    {
        content = content.child(
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap_2()
                .text_xs()
                .text_color(rgb(0x93a3b6))
                .child("待满足")
                .children(
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|item| missing_condition(item, e)),
                ),
        );
    }
    Some(section_box("锁定条件", content).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_nature_keeps_alternatives_and_other_terms_separate() {
        assert_eq!(
            missing_nature("性格·固执/加物攻/生命减速度"),
            Some(("固执/", "物攻/生命", "速度"))
        );
        assert_eq!(
            missing_nature("性格·加任意减魔攻"),
            Some(("", "任意", "魔攻"))
        );
        assert_eq!(missing_nature("性格·固执/警惕"), None);
        assert_eq!(missing_nature("加成·物攻"), None);
        assert_eq!(missing_nature("性格·加魔攻减"), None);
    }
    #[test]
    fn nature_stats_skip_placeholders_instead_of_drawing_orphan_arrows() {
        for missing in [Value::Null, "".into(), "   ".into(), "—".into(), "-".into()] {
            assert_eq!(nature_stat(&missing), None);
        }
        assert_eq!(nature_stat(&Value::from(" 物攻 ")), Some("物攻"));
    }
    #[test]
    fn only_actual_hits_receive_marks() {
        let mut eval = serde_json::json!({"tracked":true,"full":false,"matched_bonus":["物攻"],"matched_medals":["小不点"],"nature":{"match_by_down":true}});
        assert!(matched_bonus(&eval, "物攻"));
        assert!(!matched_bonus(&eval, "魔防"));
        assert!(matched_medal(&eval, "小不点"));
        assert!(!matched_medal(&eval, "大块头"));
        assert!(nature_flag(&eval, "match_by_down"));
        assert!(!nature_flag(&eval, "match_by_up"));
        eval["tracked"] = Value::Bool(false);
        assert!(!matched_bonus(&eval, "物攻"));
        assert!(!nature_flag(&eval, "match_by_down"));
        assert!(!matched_medal(&eval, "小不点"));
    }
    #[test]
    fn each_group_finishes_only_its_own_selected_conditions() {
        let e = serde_json::json!({
            "tracked":true, "full":false,
            "nature_total":1,"nature_matched_count":1,
            "nature":{"required":true,"matched":true,"match_by_name":true},
            "bonus_total":0,"bonus_matched_count":0,
            "medal_total":2,"medal_matched_count":1
        });
        assert!(watch::complete(&e, Group::Nature));
        assert!(!watch::complete(&e, Group::Bonus));
        assert!(!watch::complete(&e, Group::Medal));
        assert!(!nature_flag(&e, "match_by_up"));
        assert!(!nature_flag(&e, "match_by_down"));
    }
}
