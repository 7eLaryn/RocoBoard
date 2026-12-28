//! The rim animates independently of the cached card contents.
use super::*;
use board_style::watch::{self, Group};
use gpui::{AnyElement, FontWeight, StyleRefinement};

pub(super) struct CardBody {
    pub row: Value,
    pub zoom: f32,
    pub tracked_row: bool,
}
pub(super) fn avatar(row: &Value, sz: f32) -> gpui::Div {
    let path = icon_path(row["head_icon"].as_str().unwrap_or_default());
    let color = row["types"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .map(type_color)
        .unwrap_or(MINT);
    div()
        .size(px(sz))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(sz * 0.3))
        .bg(linear_gradient(
            150.,
            linear_color_stop(effects::rgb_hsla(color, 0.23), 0.),
            linear_color_stop(effects::rgb_hsla(color, 0.055), 1.),
        ))
        .border_1()
        .border_color(effects::rgb_hsla(color, 0.24))
        .child(if path.is_file() {
            img(path).size(px(sz * 0.96)).into_any_element()
        } else {
            div()
                .text_size(px(sz * 0.45))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(color))
                .child(s(row, "species").chars().next().unwrap_or('?').to_string())
                .into_any_element()
        })
}
pub(super) fn mutations(row: &Value, z: f32, compact: bool) -> Vec<AnyElement> {
    let mut out = vec![];
    if let Some(t) = board_style::mutation::for_row(row) {
        let path = board_style::mutation::icon(t);
        let name = board_style::mutation::label(t).unwrap_or_default();
        let predicted = name == "疑似异色";
        let color = t
            .get("color")
            .and_then(Value::as_str)
            .and_then(hex_color)
            .unwrap_or(C_GOLD);
        let art = path.is_some();
        if let Some(path) = path {
            out.push(
                img(path)
                    .size(px(20. * z))
                    .flex_shrink_0()
                    .into_any_element(),
            );
        }
        if (predicted || !compact || !art) && !name.is_empty() {
            out.push(
                div()
                    .text_color(rgb(color))
                    .text_size(px(12. * z))
                    .min_w_0()
                    .truncate()
                    .child(name.to_owned())
                    .into_any_element(),
            );
        }
    }
    out
}

const CARD_MEDAL_SIZE: f32 = 34.;
const WILD_MEDAL_SIZE: f32 = 30.;
const WILD_MEDAL_MIN: f32 = 24.;
pub(super) const MEDAL_GAP: f32 = 3.;

#[derive(Clone, Copy)]
pub(super) enum MedalRow {
    Battle { longqi: bool },
    Wild { available: f32 },
}

impl MedalRow {
    // Keep the footer time and the optional Dragon Knight label outside the icon budget.
    pub(super) fn layout(self, count: usize) -> (usize, f32) {
        let (slots, budget, preferred) = match self {
            Self::Battle { longqi: true } => (5, 152., CARD_MEDAL_SIZE),
            Self::Battle { longqi: false } => (6, 192., CARD_MEDAL_SIZE),
            Self::Wild { available } => {
                let slots = ((available + MEDAL_GAP) / (WILD_MEDAL_MIN + MEDAL_GAP))
                    .floor()
                    .max(1.) as usize;
                (slots, available, WILD_MEDAL_SIZE)
            }
        };
        let n = count.min(slots).max(1) as f32;
        let size = (((budget + MEDAL_GAP) / n - MEDAL_GAP).floor()).clamp(1., preferred);
        (slots, size)
    }
}

pub(super) fn medals(r: &Value, z: f32, row: MedalRow) -> Vec<AnyElement> {
    let paths = str_list(r, "medals");
    let names = medal_names(r);
    let count = paths.len().max(names.len());
    let (max, side) = row.layout(count);
    let eval = &r["watch_eval"];
    let done = watch::complete(eval, Group::Medal);
    let mut nodes = Vec::new();
    let take = if count > max {
        max.saturating_sub(1)
    } else {
        count
    };
    for i in 0..take {
        let name = names.get(i).cloned().unwrap_or_else(|| "奖".into());
        let path = paths.get(i).map(|s| icon_path(s)).unwrap_or_default();
        let hit = watch_view::matched_medal(eval, &name);
        let badge = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .size(px(z * side))
            .child(if path.is_file() {
                img(path)
                    .size(px(side * z))
                    .flex_shrink_0()
                    .into_any_element()
            } else {
                div()
                    .text_size(px(11. * z))
                    .text_color(rgb(C_GOLD))
                    .child(name.chars().take(2).collect::<String>())
                    .into_any_element()
            });
        nodes.push(watch::term(badge, hit, done, z).into_any_element());
    }
    if count > take {
        nodes.push(
            div()
                .text_size(px(z * 11.))
                .text_color(rgb(C_GOLD))
                .child(format!("+{}", count - take))
                .into_any_element(),
        );
    }
    nodes
}
fn stat(n: &str, delta: &str, matched: bool, done: bool, z: f32, compact: bool) -> AnyElement {
    let icon = stat_icon(n);
    let text = if compact && icon.is_some() {
        delta.to_owned()
    } else {
        format!("{n}{delta}")
    };
    let part = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap(px(3. * z))
        .text_size(px(13. * z))
        .whitespace_nowrap()
        .children(icon.map(|p| img(p).size(px(z * 16.))))
        .h(px(22. * z))
        .text_color(rgb(C_GOLD))
        .child(text);
    watch::term(part, matched, done, z).into_any_element()
}
fn readings(r: &Value, z: f32) -> impl IntoElement {
    let (size, voice) = highlights(r);
    let e = &r["watch_eval"];
    let hit = |a, b| watch_view::matched_medal(e, a) || watch_view::matched_medal(e, b);
    let size_hit = hit("小不点", "大块头");
    let voice_hit = hit("婉转声", "粗嗓门");
    let entries = [
        ("身高", "height", "height_pct", size, size_hit),
        ("体重", "weight", "weight_pct", size, size_hit),
        ("嗓音", "voice", "voice_pct", voice, voice_hit),
    ];
    div()
        .flex()
        .items_center()
        .h(px(60. * z))
        .rounded(px(9. * z))
        .bg(gpui::rgba(0x050d1b63))
        .children(
            entries
                .into_iter()
                .enumerate()
                .map(|(i, (name, key, pct, tint, hot))| {
                    let value = r[key]
                        .as_f64()
                        .map(|n| match i {
                            0 => format!("{:.2} m", n / 100.),
                            1 => format!("{:.2} kg", n / 1000.),
                            _ => format!("{n}"),
                        })
                        .unwrap_or_else(|| "—".into());
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2. * z))
                        .px(px(9. * z))
                        .when(i != 0, |d| {
                            d.border_l_1().border_color(gpui::rgba(0x738baa40))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(11. * z))
                                .text_color(rgb(C_MUTED))
                                .child(name)
                                .child(
                                    div()
                                        .text_color(rgb(tint.unwrap_or(0x8ac8ff)))
                                        .child(pct_text(r, pct).unwrap_or_default()),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(14. * z))
                                .font_weight(board_style::match_weight(FontWeight::MEDIUM, hot))
                                .text_color(rgb(tint.unwrap_or(C_FG)))
                                .truncate()
                                .child(value),
                        )
                        .children(r[pct].as_f64().map(|v| {
                            div()
                                .h(px(2. * z))
                                .mt(px(2. * z))
                                .w_full()
                                .rounded_full()
                                .bg(rgb(0x233347))
                                .child(
                                    div()
                                        .rounded_full()
                                        .h_full()
                                        .w(gpui::relative((v as f32 / 100.).clamp(0., 1.)))
                                        .bg(rgb(tint.unwrap_or(0x527799))),
                                )
                        }))
                }),
        )
}
impl Render for CardBody {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let z = self.zoom;
        let r = &self.row;
        let e = &r["watch_eval"];
        let (label, c, bg) = match r["pet_state"].as_str() {
            Some("fighting") => ("战斗中", 0x91ccff, 0x193856),
            Some("shield_broken") => ("已破盾", 0xffd37b, 0x463623),
            Some("caught") => ("已捕捉", MINT, 0x153c39),
            _ => ("已结束", 0xa9b9ce, 0x27344a),
        };
        let mut types = Vec::new();
        let icons = str_list(r, "type_icons");
        for (i, name) in str_list(r, "types").into_iter().enumerate() {
            if i > 0 {
                types.push(
                    div()
                        .text_color(rgb(0xffffff))
                        .child("/")
                        .into_any_element(),
                );
            }
            if let Some(path) = icons.get(i).map(|p| icon_path(p)).filter(|p| p.is_file()) {
                types.push(img(path).size(px(16. * z)).into_any_element());
            }
            types.push(
                div()
                    .text_color(rgb(type_color(&name)))
                    .child(name)
                    .into_any_element(),
            );
        }
        let level = r["level"]
            .as_i64()
            .map(|n| format!("Lv.{n}"))
            .unwrap_or_default();
        let gender = r["gender"].as_str().unwrap_or_default().to_owned();
        let nature_mark = watch::nature(e);
        let bonus_done = watch::complete(e, Group::Bonus);
        let nature_field = |text: gpui::Div, flag: &str| {
            nature_mark
                .field(
                    text.flex()
                        .items_center()
                        .h(px(22. * z))
                        .text_size(px(14. * z)),
                    watch_view::nature_flag(e, flag),
                    z,
                )
                .into_any_element()
        };
        let mut nature = vec![nature_field(
            div().text_color(rgb(C_FG)).child(s(r, "nature")),
            "match_by_name",
        )];
        for (key, up, flag) in [
            ("nature_up", true, "match_by_up"),
            ("nature_down", false, "match_by_down"),
        ] {
            if let Some(name) = watch_view::nature_stat(&r[key]) {
                nature.push(nature_field(watch_view::nature_term(name, up), flag));
            }
        }
        let bonus = bonus_items(r);
        let mut stats = Vec::new();
        for (n, v) in bonus.iter().take(4) {
            let delta = v.map(|x| format!(" +{x}")).unwrap_or_default();
            stats.push(stat(
                n,
                &delta,
                watch_view::matched_bonus(e, n),
                bonus_done,
                z,
                bonus.len() > 3,
            ));
        }
        if bonus.len() > 4 {
            stats.push(
                div()
                    .text_size(px(12. * z))
                    .text_color(rgb(C_GOLD))
                    .child(format!("另{}项", bonus.len() - 4))
                    .into_any_element(),
            );
        }
        if stats.is_empty() {
            stats.push(div().text_color(rgb(C_DIM)).child("—").into_any_element());
        }
        let row = |title: &'static str, done: bool, parts: Vec<AnyElement>| {
            div()
                .flex()
                .items_center()
                .gap(px(7. * z))
                .h(px(26. * z))
                .text_size(px(12. * z))
                .whitespace_nowrap()
                .overflow_hidden()
                .child(watch_view::group_title(title, done && !watch::full(e), z))
                .children(parts)
        };
        let badges = medals(
            r,
            z,
            MedalRow::Battle {
                longqi: b(r, "from_longqi"),
            },
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_between()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10. * z))
                    .h(px(60. * z))
                    .child(avatar(r, 53. * z))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4. * z))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6. * z))
                                    .whitespace_nowrap()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(19. * z))
                                            .text_color(rgb(nick_color(mode_of(r))))
                                            .child(s(r, "species")),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(14. * z))
                                            .text_color(rgb(if gender.starts_with('♀') {
                                                C_PINK
                                            } else {
                                                C_BLUE
                                            }))
                                            .child(gender),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12. * z))
                                            .text_color(rgb(C_MUTED))
                                            .child(level),
                                    )
                                    .child(div().flex_1())
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(11.5 * z))
                                            .px(px(8. * z))
                                            .py(px(3. * z))
                                            .rounded(px(6. * z))
                                            .text_color(rgb(c))
                                            .bg(rgb(bg))
                                            .child(label),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4. * z))
                                    .text_size(px(12. * z))
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .children(types)
                                    .children(mutations(r, z, false))
                                    .child(div().flex_1())
                                    .children(r["hp"].as_i64().map(|hp| {
                                        div()
                                            .text_size(px(11. * z))
                                            .text_color(rgb(0x89d9b0))
                                            .child(format!("HP {hp}"))
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(row("性格", nature_mark.tick(), nature))
                    .child(row("加成", bonus_done, stats)),
            )
            .child(readings(r, z))
            .when(self.tracked_row, |d| {
                d.child(
                    div()
                        .h(px(25. * z))
                        .flex()
                        .items_center()
                        .children(watch::summary(e, &icons_root(), z, 284.)),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(MEDAL_GAP * z))
                    .h(px(CARD_MEDAL_SIZE * z))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(11.5 * z))
                    .text_color(rgb(C_MUTED))
                    .when(!badges.is_empty(), |d| {
                        d.child(watch_view::group_title(
                            "奖牌",
                            !watch::full(e) && watch::complete(e, Group::Medal),
                            z,
                        ))
                    })
                    .when(badges.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(rgb(C_DIM))
                                .child(if r["battle_kind"] == "dice" {
                                    "龙棋士"
                                } else {
                                    "野外战斗"
                                }),
                        )
                        .children(
                            r["dice_text"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .map(|s| div().ml_1().text_color(rgb(C_GOLD)).child(s.to_owned())),
                        )
                    })
                    .children(badges)
                    .child(div().flex_1())
                    .when(b(r, "from_longqi") && r["battle_kind"] != "dice", |d| {
                        d.child(
                            div()
                                .mr(px(3. * z))
                                .text_color(rgb(0xb69fe8))
                                .child("龙棋士"),
                        )
                    })
                    .child(
                        div()
                            .font_family("Segoe UI")
                            .flex_shrink_0()
                            .text_size(px(12. * z))
                            .child(s(r, "ts")),
                    ),
            )
    }
}
impl Dashboard {
    pub(super) fn card(
        &mut self,
        idx: usize,
        z: f32,
        tracked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let r = &self.data.rows[idx];
        let id = s(r, "id");
        let selected = self.selected.as_ref() == Some(&id);
        let kind = visual_kind(r);
        let fx = effects::card_effect(
            kind,
            &str_list(r, "types"),
            if b(&self.data.settings, "reduce_motion") {
                1.2
            } else {
                self.fx_phase
            },
            z,
            selected,
        );
        let body = self.cards.entry(idx).or_insert_with(|| {
            cx.new(|_| CardBody {
                row: r.clone(),
                zoom: z,
                tracked_row: tracked,
            })
        });
        if body.read(cx).zoom != z || body.read(cx).tracked_row != tracked {
            body.update(cx, |b, cx| {
                b.zoom = z;
                b.tracked_row = tracked;
                cx.notify();
            });
        }
        div()
            .id(("card", idx))
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(14. * z))
            .when(fx.rim.is_none(), |d| {
                d.bg(linear_gradient(
                    155.,
                    linear_color_stop(rgb(0x192941), 0.),
                    linear_color_stop(rgb(0x101a2b), 1.),
                ))
                .border(px(fx.border_width))
                .border_color(fx.border)
            })
            .when(kind == "none" && !selected, |d| {
                d.hover(|s| s.border_color(rgb(0x4a9b99)))
            })
            .cursor_pointer()
            .p(px(14. * z - fx.border_width))
            .children(fx.rim)
            .child(body.clone().cached(StyleRefinement::default().size_full()))
            .on_click(cx.listener(move |d, _, _, cx| d.open_detail(id.clone(), cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn medal_rows_reserve_space_for_time_and_scale_with_cards() {
        for longqi in [false, true] {
            let rail = MedalRow::Battle { longqi };
            let reserve = if longqi { 136. } else { 96. };
            for count in 1..=15 {
                let (slots, side) = rail.layout(count);
                let visible = count.min(slots) as f32;
                let width = visible * side + (visible - 1.) * MEDAL_GAP;
                if count <= 4 {
                    assert_eq!(side, 34.);
                }
                assert!(side >= 28.);
                for z in [0.8, 1., 1.3] {
                    assert!((width + reserve) * z <= (316. - 2. * 14.) * z + 0.01);
                }
            }
        }
    }
}
