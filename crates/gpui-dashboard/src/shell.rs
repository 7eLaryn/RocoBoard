//! The application frame stays in place when changing workspaces.
use super::*;
use gpui::{canvas, FontWeight, PathBuilder};

pub(super) fn icon(glyph: &'static str, sz: f32, color: u32) -> gpui::Div {
    div()
        .flex_shrink_0()
        .font_family("Segoe MDL2 Assets")
        .text_size(px(sz))
        .line_height(px(sz + 4.))
        .text_color(rgb(color))
        .child(glyph)
}
pub(super) fn mark() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |b, _, w, _| {
            let pos = |x: f32, y: f32| point(b.origin.x + px(x), b.origin.y + px(y));
            for (pts, color) in [
                (
                    &[
                        (1., 10.),
                        (18., 1.),
                        (35., 10.),
                        (30., 14.),
                        (18., 8.),
                        (6., 14.),
                    ][..],
                    0x83f6df,
                ),
                (
                    &[
                        (1., 14.),
                        (7., 18.),
                        (7., 23.),
                        (17., 29.),
                        (17., 36.),
                        (1., 26.),
                    ][..],
                    0x49d4c0,
                ),
                (
                    &[
                        (35., 14.),
                        (29., 18.),
                        (29., 23.),
                        (19., 29.),
                        (19., 36.),
                        (35., 26.),
                    ][..],
                    0x4eacfa,
                ),
                (
                    &[
                        (18., 11.),
                        (21., 16.),
                        (26., 18.),
                        (21., 20.),
                        (18., 25.),
                        (15., 20.),
                        (10., 18.),
                        (15., 16.),
                    ][..],
                    0xffd483,
                ),
            ] {
                let mut path = PathBuilder::fill();
                path.move_to(pos(pts[0].0, pts[0].1));
                for &(x, y) in &pts[1..] {
                    path.line_to(pos(x, y));
                }
                path.close();
                if let Ok(p) = path.build() {
                    w.paint_path(p, rgb(color));
                }
            }
        },
    )
    .size(px(36.))
}
const TITLES: [&str; 4] = ["战斗记录", "战外捕捉", "锁定提醒", "偏好设置"];
const SYMBOLS: [&str; 4] = ["\u{e80a}", "\u{e8d1}", "\u{e7c1}", "\u{e713}"];
pub(super) fn tool<F: Fn(&mut Dashboard, &mut Context<Dashboard>) + 'static>(
    id: &'static str,
    label: &'static str,
    glyph: &'static str,
    active: bool,
    f: F,
    cx: &mut Context<Dashboard>,
) -> impl IntoElement {
    let fg = if active { MINT } else { 0xc6d7eb };
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .px(px(11.))
        .h(px(33.))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(if active { 0x27605c } else { EDGE }))
        .bg(rgb(if active { 0x133536 } else { PANEL }))
        .text_color(rgb(fg))
        .text_size(px(13.))
        .whitespace_nowrap()
        .when(!glyph.is_empty(), |d| d.child(icon(glyph, 14., fg)))
        .when(!label.is_empty(), |d| d.child(label))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x234058)).border_color(rgb(0x477395)))
        .on_click(cx.listener(move |d, _, _, cx| {
            f(d, cx);
            cx.notify();
        }))
}
impl Dashboard {
    fn tab(&self) -> usize {
        if self.settings_open {
            3
        } else if self.watch_page_open {
            2
        } else {
            usize::from(self.wild_page_open)
        }
    }
    fn navigate(&mut self, tab: usize, w: &mut Window, cx: &mut Context<Self>) {
        if tab == self.tab() {
            return;
        }
        self.control_msg = None;
        self.close_detail();
        self.wild_page_open = tab == 1;
        self.settings_open = tab == 3;
        if self.settings_open {
            self.reload_position(cx);
        }
        if tab == 2 {
            self.open_watch_page(w, cx);
        } else {
            self.watch_page_open = false;
        }
        self.top();
        cx.notify();
    }
    fn sidebar(&self, rail: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = rail < 130.;
        let current = self.tab();
        let (dot, state) = if !self.data.online {
            (C_RED, "服务离线")
        } else if self.offline_mode {
            (C_MUTED, "离线模式")
        } else if self.data.toolbox_connected && self.data.upstream_ok {
            (MINT, "已连接")
        } else {
            (C_GOLD, "等待工具箱")
        };
        let lights = [
            false,
            b(&self.data.settings, "capture_outside_enabled"),
            b(&self.data.watch, "enabled"),
            false,
        ];
        let mut menu = div().flex().flex_col().gap(px(7.));
        for i in 0..4 {
            let active = current == i;
            let color = if active { MINT } else { 0x889db8 };
            if i == 3 {
                menu = menu.child(div().h(px(10.)));
            }
            menu = menu.child(
                div()
                    .id(("nav", i))
                    .cursor_pointer()
                    .h(px(40.))
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .when(compact, |d| d.justify_center())
                    .when(!compact, |d| {
                        d.px(px(13.)).child(icon(SYMBOLS[i], 15., color))
                    })
                    .rounded(px(10.))
                    .text_color(rgb(color))
                    .text_size(px(if compact { 13. } else { 14. }))
                    .whitespace_nowrap()
                    .when(active, |d| {
                        d.bg(rgb(0x123132)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active, |d| {
                        d.hover(|s| s.bg(rgb(0x192a41)).text_color(rgb(C_FG)))
                    })
                    .child(TITLES[i])
                    .when(lights[i] && !compact, |d| {
                        d.child(div().flex_1()).child(
                            div().size(px(6.)).rounded_full().bg(rgb(if i == 2 {
                                C_GOLD
                            } else {
                                MINT
                            })),
                        )
                    })
                    .on_click(cx.listener(move |d, _, w, cx| d.navigate(i, w, cx))),
            );
        }
        div()
            .w(px(rail))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .px(px(if compact { 8. } else { 12. }))
            .border_r_1()
            .border_color(rgb(0x203049))
            .bg(linear_gradient(
                172.,
                linear_color_stop(rgb(0x0d1626), 0.),
                linear_color_stop(rgb(0x0a1120), 1.),
            ))
            .child(
                div()
                    .h(px(81.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .child(mark())
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(1.))
                                .child(
                                    div()
                                        .text_size(px(18.))
                                        .font_weight(FontWeight::BOLD)
                                        .child("洛克看板"),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(0x7c97b6))
                                        .text_size(px(11.))
                                        .child("RocoBoard"),
                                ),
                        )
                    }),
            )
            .child(menu)
            .child(div().flex_1())
            .child(
                div()
                    .px(px(if compact { 0. } else { 10. }))
                    .pb_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(7.))
                            .text_size(px(12.))
                            .text_color(rgb(dot))
                            .child(div().rounded_full().size(px(7.)).bg(rgb(dot)))
                            .child(state),
                    )
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .text_center()
                                .text_size(px(11.))
                                .text_color(rgb(C_DIM))
                                .child(format!("工具箱基线  v{}", compat::baseline_version())),
                        )
                    }),
            )
            .child(div().h(px(1.)).bg(rgb(EDGE)).mb_2())
            .child(
                div()
                    .id("quit")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .rounded_lg()
                    .h(px(38.))
                    .mb_3()
                    .text_size(px(13.))
                    .text_color(rgb(C_MUTED))
                    .hover(|s| s.bg(rgb(0x382333)).text_color(rgb(0xff9a9d)))
                    .when(!compact, |d| d.child(icon("\u{e7e8}", 15., C_MUTED)))
                    .child("退出看板")
                    .on_click(cx.listener(|d, _, _, cx| d.quit_board(cx))),
            )
    }
    fn header(&self, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tab();
        let pending = self.loading || self.refresh;
        let on = self.data.overlay_enabled;
        div()
            .h(px(66.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(20.))
            .child(
                div()
                    .text_size(px(23.))
                    .font_weight(FontWeight::BOLD)
                    .flex_shrink_0()
                    .child(TITLES[tab]),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(rgb(
                        if self
                            .control_msg
                            .as_deref()
                            .is_some_and(|s| s.contains("失败"))
                        {
                            C_RED
                        } else {
                            MINT
                        },
                    ))
                    .child(self.control_msg.clone().unwrap_or_default()),
            )
            .when(tab < 2, |d| {
                d.child(
                    div()
                        .w(px(if width > 880. { 240. } else { 198. }))
                        .h(px(34.))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .bg(rgb(0x101c2e))
                        .border_1()
                        .border_color(rgb(EDGE))
                        .rounded(px(9.))
                        .child(icon("\u{e721}", 14., C_MUTED))
                        .child(div().flex_1().min_w_0().child(self.search.clone()))
                        .when(!self.query.is_empty(), |d| {
                            d.child(
                                div()
                                    .id("erase")
                                    .cursor_pointer()
                                    .child(icon("\u{e711}", 11., C_MUTED))
                                    .on_click(cx.listener(|d, _, _, cx| {
                                        d.search.update(cx, |i, cx| i.set_text_silent("", cx))
                                    })),
                            )
                        }),
                )
            })
            .child(controls::toggle(
                "overlay",
                "悬浮窗",
                on,
                b(&self.data.settings, "reduce_motion"),
                |d, cx| {
                    d.apply_settings(
                        serde_json::json!({"overlay_enabled":!d.data.overlay_enabled}),
                        cx,
                    )
                },
                cx,
            ))
            .child(tool(
                "refresh",
                if pending { "刷新中" } else { "刷新" },
                "\u{e72c}",
                false,
                |d, _| {
                    d.refresh = true;
                    d.control_msg = Some("正在刷新…".into());
                },
                cx,
            ))
    }
}
impl Render for Dashboard {
    fn render(&mut self, win: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let w = f32::from(win.viewport_size().width);
        let rail = if w < 1120. { 91. } else { 162. };
        let width = w - rail;
        let tab = self.tab();
        if tab != 0 {
            self.fx_active = false;
        }
        let body = match tab {
            3 => self.settings_page(cx).into_any_element(),
            2 => self.watch_manage_page(cx).into_any_element(),
            _ => self.history(width, cx),
        };
        let body = if b(&self.data.settings, "reduce_motion") {
            body
        } else {
            div()
                .size_full()
                .child(body)
                .with_animation(
                    ("enter-view", tab),
                    Animation::new(Duration::from_millis(145))
                        .with_easing(|p| 1. - (1. - p).powi(3)),
                    |d, p| d.opacity(0.48 + 0.52 * p),
                )
                .into_any_element()
        };
        div()
            .relative()
            .size_full()
            .flex()
            .on_mouse_move(cx.listener(Self::slider_drag))
            .on_mouse_move(cx.listener(Self::position_drag))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::slider_release))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::slider_release))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::position_release))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(Self::position_release))
            .bg(rgb(0x0b1321))
            .font_family("Microsoft YaHei UI")
            .text_color(rgb(C_FG))
            .child(self.sidebar(rail, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.header(width, cx))
                    .child(div().flex_1().min_h_0().overflow_hidden().child(body)),
            )
            .children(self.detail_layer(cx))
    }
}
