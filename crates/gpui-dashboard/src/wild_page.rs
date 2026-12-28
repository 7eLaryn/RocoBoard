//! The header and every virtualized capture row share the same column budget.
use super::*;
use board_style::watch::{self, Group};
use gpui::{AnyElement, Div, FontWeight, StyleRefinement};

pub(super) const ROW_HEIGHT: f32 = 70.;
pub(super) const ROW_GAP: f32 = 7.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    inset: f32,
    species: f32,
    nature: f32,
    bonus: f32,
    time: f32,
    medals: f32,
    compact: bool,
}

impl Layout {
    fn new(width: f32) -> Self {
        // At 800px the sidebar and margins leave 669px. Reserve one mutation
        // beside the name and five 24px medals, with both arrows and three +10s.
        let stretch = ((width - 669.) / 320.).clamp(0., 1.);
        let scale = |lo: f32, hi: f32| lo + ((hi - lo) * stretch).floor();
        let inset = scale(8., 15.);
        let species = scale(127., 212.);
        let nature = scale(145., 205.);
        let bonus = scale(173., 212.);
        let time = scale(74., 90.);
        let medals = (width - 2. * (inset + 1.) - species - nature - bonus - time).max(0.);
        Self {
            inset,
            species,
            nature,
            bonus,
            time,
            medals,
            compact: bonus < 196.,
        }
    }

    fn font(self) -> f32 {
        if self.compact {
            15.
        } else {
            16.
        }
    }
    fn gap(self) -> f32 {
        if self.compact {
            3.
        } else {
            6.
        }
    }
}

fn column(width: f32) -> Div {
    div()
        .flex()
        .items_center()
        .w(px(width))
        .min_w_0()
        .flex_shrink_0()
        .whitespace_nowrap()
        .overflow_hidden()
}

// In the table the group names live in the shared header. Keep a completed
// column's check just above its first value, outside the horizontal budget.
fn group_column(width: f32, done: bool) -> Div {
    column(width).relative().h_full().when(done, |d| {
        d.child(
            div()
                .absolute()
                .top(px(5.))
                .left(px(2.))
                .child(watch::check(1.)),
        )
    })
}

fn term(d: Div, matched: bool, done: bool, pad: f32) -> Div {
    watch::term(
        d.flex()
            .items_center()
            .flex_shrink_0()
            .h(px(27.))
            .px(px(pad)),
        matched,
        done,
        1.,
    )
}

pub(super) fn legend(width: f32) -> impl IntoElement {
    let l = Layout::new(width);
    div()
        .flex()
        .px(px(l.inset + 1.))
        .h(px(30.))
        .flex_shrink_0()
        .items_center()
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(C_MUTED))
        .child(column(l.species).child("精灵 / 突变"))
        .child(column(l.nature).pl(px(3.)).child("性格"))
        .child(column(l.bonus).pl(px(2.)).child("加成"))
        .child(column(l.medals).child("奖牌"))
        .child(column(l.time).justify_end().child("捕捉时间"))
}

fn species_cell(r: &Value, l: Layout) -> Div {
    let name = s(r, "species");
    let face = if l.compact { 40. } else { 44. };
    let tag_zoom = if l.compact { 1.05 } else { 1.15 };
    let font = if l.compact { 16. } else { 18. };
    let gap = if l.compact { 4. } else { 7. };
    let tags = card::mutations(r, tag_zoom, true);
    let stack = !tags.is_empty()
        && face + gap * 3. + name.chars().count() as f32 * font + 20. * tag_zoom > l.species;
    let font = if stack {
        ((l.species - face - 2. * gap) / name.chars().count().max(1) as f32)
            .floor()
            .clamp(13., font)
    } else {
        font
    };
    let name = div()
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(font))
        .text_color(rgb(nick_color(mode_of(r))))
        .child(name);
    let cell = column(l.species)
        .pr(px(gap))
        .gap(px(gap))
        .child(card::avatar(r, face));
    if stack {
        cell.child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap(px(2.))
                .child(name)
                .child(div().flex().items_center().gap(px(4.)).children(tags)),
        )
    } else {
        cell.child(name).children(tags)
    }
}

fn nature_cell(r: &Value, l: Layout) -> Div {
    let eval = &r["watch_eval"];
    let name_hit = watch_view::nature_flag(eval, "match_by_name");
    let mark = watch::list_nature(eval);
    let field = |content: Div, hit: bool| {
        mark.field(
            content
                .flex()
                .items_center()
                .flex_shrink_0()
                .h(px(27.))
                .px(px(3.)),
            hit,
            1.,
        )
    };
    let mut cell = group_column(l.nature, mark.tick())
        .gap(px(l.gap()))
        .text_size(px(l.font()))
        .child(field(
            div().text_color(rgb(C_FG)).child(s(r, "nature")),
            name_hit,
        ));
    for (key, up, flag) in [
        ("nature_up", true, "match_by_up"),
        ("nature_down", false, "match_by_down"),
    ] {
        if let Some(name) = watch_view::nature_stat(&r[key]) {
            let hit = watch_view::nature_flag(eval, flag);
            cell = cell.child(field(watch_view::nature_term(name, up), hit));
        }
    }
    cell
}

fn bonus_cell(r: &Value, l: Layout) -> Div {
    let items = bonus_items(r);
    let done = watch::complete(&r["watch_eval"], Group::Bonus);
    let mut cell = group_column(l.bonus, done && !watch::full(&r["watch_eval"]))
        .gap(px(l.gap()))
        .text_color(rgb(0xd8e6f9));
    if items.is_empty() {
        return cell.child(div().text_color(rgb(C_DIM)).child("—"));
    }
    let visible = if items.len() > 3 { 2 } else { 3 };
    let side = if l.compact { 20. } else { 22. };
    let pad = if l.compact { 2. } else { 3. };
    for (name, value) in items.iter().take(visible) {
        let hit = watch_view::matched_bonus(&r["watch_eval"], name);
        let icon = stat_icon(name);
        let icon_missing = icon.is_none();
        let label = if let Some(path) = icon {
            img(path).size(px(side)).flex_shrink_0().into_any_element()
        } else {
            div()
                .text_size(px(if l.compact { 12. } else { 13. }))
                .child(name.clone())
                .into_any_element()
        };
        let content = div()
            .gap(px(2.))
            .text_size(px(if icon_missing {
                l.font() - 2.
            } else {
                l.font() - 1.
            }))
            .child(label)
            .children(value.map(|n| div().font_family("Segoe UI").child(format!("+{n}"))));
        cell = cell.child(term(content, hit, done, pad));
    }
    if items.len() > visible {
        cell = cell.child(
            div()
                .text_size(px(13.))
                .child(format!("+{}", items.len() - visible)),
        );
    }
    cell
}

// Only the visible portion of a single page is materialized. The parent owns
// hover and click state, so the expensive contents can be reused while scrolling.
pub(super) struct RowBody {
    row: Value,
    layout: Layout,
}

impl Render for RowBody {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let r = &self.row;
        let l = self.layout;
        let eval = &r["watch_eval"];
        let rail = card::MedalRow::Wild {
            available: l.medals,
        };
        let badges = card::medals(r, 1., rail);
        div()
            .size_full()
            .flex()
            .items_center()
            .text_size(px(l.font()))
            .child(species_cell(r, l))
            .child(nature_cell(r, l))
            .child(bonus_cell(r, l))
            .child(
                group_column(
                    l.medals,
                    !watch::full(eval) && watch::complete(eval, Group::Medal),
                )
                .gap(px(card::MEDAL_GAP))
                .text_color(rgb(C_DIM))
                .when(badges.is_empty(), |d| d.child("—"))
                .children(badges),
            )
            .child(
                column(l.time)
                    .justify_end()
                    .text_color(rgb(0xb7c9e0))
                    .text_size(px(l.font() - 1.))
                    .child(div().font_family("Segoe UI").child(s(r, "ts"))),
            )
    }
}

impl Dashboard {
    pub(super) fn wild_row(
        &mut self,
        idx: usize,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let r = &self.data.wild[idx];
        let id = s(r, "id");
        let layout = Layout::new(width);
        let body = self.wild_cards.entry(idx).or_insert_with(|| {
            cx.new(|_| RowBody {
                row: r.clone(),
                layout,
            })
        });
        if body.read(cx).layout != layout {
            body.update(cx, |row, cx| {
                row.layout = layout;
                cx.notify();
            });
        }
        div()
            .id(("wild", idx))
            .relative()
            .flex()
            .items_center()
            .px(px(layout.inset))
            .h_full()
            .w_full()
            .rounded(px(10.))
            .bg(rgb(0x131f32))
            .border_1()
            .border_color(rgb(0x21334b))
            .hover(|s| s.bg(rgb(0x1c2f47)).border_color(rgb(0x438582)))
            .cursor_pointer()
            .child(body.clone().cached(StyleRefinement::default().size_full()))
            .children(watch::list_frame(&r["watch_eval"], 10., 1.))
            .on_click(cx.listener(move |d, _, _, cx| d.open_detail(id.clone(), cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capture_rows_reserve_time_text_and_medals_across_all_widths() {
        for width in 669..=2200 {
            let l = Layout::new(width as f32);
            assert!(l.medals >= 5. * 24. + 4. * card::MEDAL_GAP);
            let rail = card::MedalRow::Wild {
                available: l.medals,
            };
            assert!(l.nature >= 8. * l.font() + 18. + 2. * l.gap());
            // Three two-digit bonuses, the gaps and the gutter to medals.
            let term = if l.compact { 53. } else { 58. };
            assert!(l.bonus >= term * 3. + l.gap() * 2. + 8.);
            assert!(l.time >= 74.);
            assert_eq!(rail.layout(3).1, 30.);
            for count in 1..=16 {
                let (slots, side) = rail.layout(count);
                let n = count.min(slots) as f32;
                assert!((24.0..=30.0).contains(&side));
                assert!(side * n + card::MEDAL_GAP * (n - 1.) <= l.medals + 0.01);
            }
        }
    }
    #[test]
    fn one_mutation_leaves_space_for_an_extra_medal_at_both_sizes() {
        let rail = |w| card::MedalRow::Wild {
            available: Layout::new(w).medals,
        };
        assert_eq!(rail(669.).layout(5), (5, 24.));
        assert_eq!(rail(669.).layout(6), (5, 24.));
        assert_eq!(rail(1078.).layout(10).1, 30.);
        assert_eq!(rail(1078.).layout(12), (12, 24.));
    }
}
