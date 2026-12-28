//! The server selects the matching rule. Both clients display that same rule.
use gpui::{canvas, div, img, point, px, rgb, Div, FontWeight, ParentElement, PathBuilder, Styled};
use serde_json::Value;
use std::path::{Path, PathBuf};

const GREEN: u32 = 0x62e6a4;
const GOLD: u32 = 0xffce75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Nature,
    Bonus,
    Medal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NatureMark {
    Partial,
    Tick,
    Double,
    BoldOnly,
}

pub fn full(e: &Value) -> bool {
    e["tracked"] == true && e["full"] == true
}

pub fn list_nature(e: &Value) -> NatureMark {
    if full(e) {
        NatureMark::BoldOnly
    } else {
        nature(e)
    }
}

/// A match on just one of two requested directions is still partial. When
/// nature itself passed via exactly one direction, only that side was requested.
/// The overall lock result is independent and may still be perfect.
pub fn nature(e: &Value) -> NatureMark {
    if !complete(e, Group::Nature) {
        return NatureMark::Partial;
    }
    let n = &e["nature"];
    if n["match_by_name"] != true && ((n["match_by_up"] == true) ^ (n["match_by_down"] == true)) {
        NatureMark::Double
    } else {
        NatureMark::Tick
    }
}

impl NatureMark {
    pub fn tick(self) -> bool {
        self == Self::Tick
    }

    pub fn field(self, d: Div, hit: bool, zoom: f32) -> Div {
        if !hit || self != Self::Double {
            return term(d, hit, self != Self::Partial, zoom);
        }
        d.font_weight(FontWeight::BOLD).relative().child(
            canvas(
                |_, _, _| (),
                move |b, _, win, _| {
                    let dpi = win.scale_factor();
                    let (stroke, gap) = double_line(zoom, dpi);
                    let bottom = (f32::from(b.origin.y + b.size.height) * dpi).round() / dpi;
                    for offset in [stroke, stroke * 2. + gap] {
                        let rect = gpui::Bounds::new(
                            point(b.origin.x, px(bottom - offset)),
                            gpui::size(b.size.width, px(stroke)),
                        );
                        win.paint_quad(gpui::fill(rect, rgb(GOLD)));
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }
}

fn double_line(zoom: f32, dpi: f32) -> (f32, f32) {
    let stroke = (0.8 * zoom * dpi).round().max(1.) / dpi;
    let gap = (1.5 * zoom * dpi).round().max(1.) / dpi;
    (stroke, gap)
}

/// An unconstrained group is neutral. Never treat zero of zero as a match.
pub fn complete(e: &Value, group: Group) -> bool {
    if e["tracked"] != true {
        return false;
    }
    let (total, hits) = match group {
        Group::Nature => ("nature_total", "nature_matched_count"),
        Group::Bonus => ("bonus_total", "bonus_matched_count"),
        Group::Medal => ("medal_total", "medal_matched_count"),
    };
    match e[total].as_u64() {
        Some(n) => n > 0 && e[hits].as_u64() == Some(n),
        None if group == Group::Nature => {
            e["nature"]["required"] == true && e["nature"]["matched"] == true
        }
        None => {
            let items = if group == Group::Bonus {
                "bonuses"
            } else {
                "medals"
            };
            e[items]
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(|x| x["matched"] == true))
        }
    }
}

/// Draw inside the reserved slot. A check replaces individual underlines when
/// the entire group is satisfied, even if the record has unrelated extras.
pub fn term(d: Div, hit: bool, done: bool, zoom: f32) -> Div {
    if !hit {
        return d;
    }
    let d = d.font_weight(FontWeight::BOLD);
    if done {
        return d;
    }
    d.relative().child(
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .h(px((1.7 * zoom).max(1.)))
            .rounded_full()
            .bg(rgb(GOLD)),
    )
}

/// Draw a vector tick so the mark has a consistent shape across Windows fonts.
pub fn check(zoom: f32) -> Div {
    div().size(px(12. * zoom)).flex_shrink_0().child(
        canvas(
            |_, _, _| (),
            move |b, _, win, _| {
                let at =
                    |x: f32, y: f32| point(b.origin.x + px(x * zoom), b.origin.y + px(y * zoom));
                let mut p = PathBuilder::stroke(px(2.1 * zoom));
                p.move_to(at(1., 6.));
                p.line_to(at(4.6, 9.4));
                p.line_to(at(11., 2.4));
                if let Ok(path) = p.build() {
                    win.paint_path(path, rgb(GREEN));
                }
            },
        )
        .size_full(),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Missing<'a> {
    Nature(&'a str, Option<bool>),
    Bonus(&'a str),
    Medal(&'a str),
}

fn missing(e: &Value) -> Vec<Missing<'_>> {
    let mut out = Vec::new();
    if e["tracked"] != true || e["full"] == true {
        return out;
    }
    let terms = e["missing"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    if !complete(e, Group::Nature) {
        // The API combines both requested directions into one condition. Only
        // show the failed direction, preserving alternatives and exact names.
        for name in terms.clone().filter_map(|s| s.strip_prefix("性格·")) {
            if let Some((prefix, (up, down))) = name
                .split_once('加')
                .and_then(|(prefix, pair)| Some((prefix, pair.split_once('减')?)))
            {
                let prefix = prefix.trim_end_matches('/');
                if !prefix.is_empty() {
                    out.push(Missing::Nature(prefix, None));
                }
                for (stat, key, rising) in
                    [(up, "match_by_up", true), (down, "match_by_down", false)]
                {
                    if !matches!(stat, "" | "任意" | "不限") && e["nature"][key] != true {
                        out.push(Missing::Nature(stat, Some(rising)));
                    }
                }
            } else if !name.is_empty() {
                out.push(Missing::Nature(name, None));
            }
        }
    }
    for (group, key, prefix) in [
        (Group::Bonus, "bonuses", "加成·"),
        (Group::Medal, "medals", "奖牌·"),
    ] {
        if complete(e, group) {
            continue;
        }
        let items = e[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|x| x["matched"] == false)
            .filter_map(|x| x["name"].as_str());
        for name in terms
            .clone()
            .filter_map(|s| s.strip_prefix(prefix))
            .chain(items)
        {
            let item = if group == Group::Bonus {
                Missing::Bonus(name)
            } else {
                Missing::Medal(name)
            };
            if !name.is_empty() && !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}

impl Missing<'_> {
    // Allow only the original toolbox art. User-provided names are never paths.
    fn asset(self) -> Option<&'static str> {
        Some(match self {
            Self::Bonus("生命") => "filter/ui_pet_attribute_01_png.webp",
            Self::Bonus("物攻") => "filter/ui_pet_attribute_02_png.webp",
            Self::Bonus("物防" | "防御") => "filter/ui_pet_attribute_03_png.webp",
            Self::Bonus("魔攻") => "filter/ui_pet_attribute_04_png.webp",
            Self::Bonus("魔防") => "filter/ui_pet_attribute_05_png.webp",
            Self::Bonus("速度") => "filter/ui_pet_attribute_06_png.webp",
            Self::Medal("大块头") => "medal/img_MedalIcon_Huge.webp",
            Self::Medal("小不点") => "medal/img_MedalIcon_Mini.webp",
            Self::Medal("婉转声") => "medal/img_MedalIcon_high.webp",
            Self::Medal("粗嗓门") => "medal/img_MedalIcon_low.webp",
            Self::Medal("完美无瑕") => "medal/img_MedalIcon_Perfect.webp",
            _ => return None,
        })
    }
    fn label(self) -> (String, u32) {
        match self {
            Self::Nature(name, Some(up)) => (
                crate::nature_text(name, up),
                if up {
                    crate::NATURE_UP
                } else {
                    crate::NATURE_DOWN
                },
            ),
            Self::Nature(name, None) | Self::Bonus(name) | Self::Medal(name) => {
                (name.to_owned(), 0xcbd9ed)
            }
        }
    }
}

fn asset_path(root: &Path, rel: &'static str) -> Option<PathBuf> {
    use std::{cell::RefCell, collections::HashMap};
    thread_local! {
        static ASSETS: RefCell<HashMap<PathBuf, bool>> = RefCell::default();
    }
    let path = root.join(rel);
    ASSETS.with_borrow_mut(|cache| {
        let exists = *cache.entry(path.clone()).or_insert_with(|| path.is_file());
        exists.then_some(path)
    })
}

/// A full card uses one white check inside a green disk. Draw the check
/// explicitly to avoid the square background of the platform emoji.
pub fn full_mark(side: f32) -> Div {
    div().size(px(side)).flex_shrink_0().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, win, _| {
                let scale = side / 20.;
                let radius = px(side * 0.5);
                win.paint_quad(gpui::fill(bounds, rgb(0x22b568)).corner_radii(radius));
                let at = |x: f32, y: f32| {
                    point(
                        bounds.origin.x + px(x * scale),
                        bounds.origin.y + px(y * scale),
                    )
                };
                let mut tick = PathBuilder::stroke(px(2.55 * scale));
                tick.move_to(at(4.2, 9.9));
                tick.line_to(at(8.35, 14.05));
                tick.line_to(at(15.8, 6.35));
                if let Ok(path) = tick.build() {
                    win.paint_path(path, rgb(0xffffff));
                }
            },
        )
        .size_full(),
    )
}

/// Lists use only a static stroke. Painting it inside the existing row keeps
/// the same content width and avoids moving medals when a capture updates.
pub fn list_frame(e: &Value, radius: f32, zoom: f32) -> Option<Div> {
    full(e).then(|| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .rounded(px(radius * zoom))
            .border(px(1.8 * zoom))
            .border_color(rgb(GREEN))
    })
}

/// The caller supplies the unscaled width. Use the existing summary space;
/// never push medals or timestamps away to make room for the missing items.
pub fn summary(e: &Value, icons_root: &Path, zoom: f32, width: f32) -> Option<Div> {
    if e["tracked"] != true || width < 12. {
        return None;
    }
    let unit = |v: f32| px(v * zoom);
    let mut row = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .whitespace_nowrap()
        .max_w(unit(width))
        .h(unit(20.))
        .gap(unit(3.))
        .overflow_hidden();
    if e["full"] == true {
        return Some(row.child(full_mark(width.min(20.) * zoom)));
    }
    let items = missing(e);
    if items.is_empty() {
        return None;
    }
    let mut icons = Vec::with_capacity(items.len());
    let mut units = 0.;
    for item in items {
        let path = item.asset().and_then(|s| asset_path(icons_root, s));
        let weight = if path.is_some() {
            1.
        } else {
            let (name, _) = item.label();
            (name.chars().count() as f32 * 0.78 + 0.16).min(5.)
        };
        units += weight;
        icons.push((item, path, weight));
    }
    let gap = if units * 18. > width { 1. } else { 3. };
    let side = ((width - (icons.len() - 1) as f32 * gap) / units).clamp(12., 19.);
    row = row.gap(unit(gap));
    let mut left = width;
    let count = icons.len();
    for (i, (item, path, weight)) in icons.into_iter().enumerate() {
        let size = weight * side;
        let more = i + 1 < count;
        if size > left + 0.01 || (more && size + gap + 12. > left + 0.01) {
            row = row.child(
                div()
                    .text_size(unit(11.))
                    .text_color(rgb(0xb5c8df))
                    .child("…"),
            );
            break;
        }
        if let Some(path) = path {
            row = row.child(img(path).size(unit(side)).flex_shrink_0());
        } else {
            let (text, color) = item.label();
            row = row.child(
                div()
                    .max_w(unit(size))
                    .flex_shrink_0()
                    .truncate()
                    .text_size(unit((side * 0.76).min(13.)))
                    .text_color(rgb(color))
                    .child(text),
            );
        }
        left -= size + gap;
    }
    Some(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_only_frame_tracked_full_matches() {
        let mut e =
            json!({"tracked":true,"full":false,"missing":["性格·固执","加成·速度","奖牌·大块头"]});
        assert!(list_frame(&e, 10., 1.).is_none());
        assert!(summary(&e, Path::new("."), 1., 224.).is_some());
        e["full"] = true.into();
        assert!(list_frame(&e, 7., 0.8).is_some());
        e["nature"] = json!({"required":true,"matched":true,"match_by_up":true});
        assert_eq!(nature(&e), NatureMark::Double);
        assert_eq!(list_nature(&e), NatureMark::BoldOnly);
        assert!(!list_nature(&e).tick());
        e["tracked"] = false.into();
        assert!(list_frame(&e, 10., 1.).is_none());
    }

    #[test]
    fn one_direction_gets_two_lines_independent_of_the_overall_result() {
        for full in [true, false] {
            for up in [true, false] {
                let mut e = json!({"tracked":true,"full":full,"nature_total":1,"nature_matched_count":1,
                    "nature":{"required":true,"matched":true,"match_by_up":up,"match_by_down":!up}});
                assert_eq!(nature(&e), NatureMark::Double);
                assert!(!nature(&e).tick());
                e["nature"]["match_by_name"] = true.into();
                assert!(nature(&e).tick());
                e["nature"]["match_by_name"] = false.into();
                e["nature"]["match_by_up"] = true.into();
                e["nature"]["match_by_down"] = true.into();
                assert!(nature(&e).tick());
                e["nature"]["match_by_down"] = false.into();
                e["nature"]["matched"] = false.into();
                e["nature_matched_count"] = 0.into();
                assert_eq!(nature(&e), NatureMark::Partial);
            }
        }
    }

    #[test]
    fn thin_lines_have_at_least_one_clear_physical_pixel_between_them() {
        for dpi in [1., 1.25, 1.5, 2.] {
            for zoom in [0.8, 1., 1.3] {
                let (stroke, gap) = double_line(zoom, dpi);
                assert!(stroke * dpi >= 1. && gap * dpi >= 1.);
                assert!(2. * stroke + gap <= 4. * zoom);
            }
        }
    }

    #[test]
    fn only_complete_requested_groups_get_ticks() {
        let mut e = json!({"tracked":true,"full":false,
            "nature_total":1,"nature_matched_count":1,"bonus_total":3,"bonus_matched_count":2,
            "medal_total":0,"medal_matched_count":0});
        assert!(complete(&e, Group::Nature));
        assert!(!complete(&e, Group::Bonus));
        assert!(!complete(&e, Group::Medal));
        e["tracked"] = false.into();
        assert!(!complete(&e, Group::Nature));
        assert!(summary(&e, Path::new("."), 1., 180.).is_none());
    }

    #[test]
    fn a_partial_nature_hides_the_satisfied_direction() {
        let e = json!({"tracked":true,"nature":{"match_by_up":true},
            "missing":["加成·魔防","性格·加魔防减速度/物攻","奖牌·小不点"],
            "bonuses":[{"name":"魔防","matched":false},{"name":"生命","matched":true}]});
        assert_eq!(
            missing(&e),
            [
                Missing::Nature("速度/物攻", Some(false)),
                Missing::Bonus("魔防"),
                Missing::Medal("小不点")
            ]
        );
    }

    #[test]
    fn exact_names_and_no_limit_are_not_interpreted_as_icons() {
        let mut e = json!({"tracked":true,"missing":["性格·固执/调皮"]});
        assert_eq!(missing(&e), [Missing::Nature("固执/调皮", None)]);
        e["missing"] = json!(["性格·加物攻减不限"]);
        assert_eq!(missing(&e), [Missing::Nature("物攻", Some(true))]);
        assert!(Missing::Bonus("../unknown").asset().is_none());
    }

    #[test]
    fn full_takes_precedence_and_does_not_depend_on_perfect_medal() {
        let e = json!({"tracked":true,"full":true,"missing":["奖牌·完美无瑕"]});
        assert!(missing(&e).is_empty());
        assert!(summary(&e, Path::new("."), 1., 60.).is_some());
        assert!(!complete(&e, Group::Medal));
        let e = json!({"tracked":true,"full":false,"medals":[{"name":"完美无瑕","matched":true}],"missing":["加成·速度"]});
        assert!(complete(&e, Group::Medal));
        assert_eq!(missing(&e), [Missing::Bonus("速度")]);
    }
}
