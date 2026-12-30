//! Primary-screen overlay position. Drafts live outside the server settings
//! queue so a background poll never overwrites an edit or resets a drag.
use super::*;
use board_style::placement::{
    self, Geometry, Layout, Position, MAX_OPACITY, MAX_ZOOM, MIN_OPACITY, MIN_ZOOM,
};
use gpui::{canvas, AnyElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use settings_ui::option;
use std::{cell::Cell, rc::Rc};

const AXIS_WIDTH: f32 = 250.;
const AXIS_LABEL_WIDTH: f32 = 72.;

pub(super) const KEYS: [&str; 4] = [
    "overlay_offset_x",
    "overlay_y",
    "overlay_zoom_percent",
    "overlay_opacity_percent",
];
const MIN_ZOOM_PERCENT: i32 = (MIN_ZOOM * 100.0) as i32;
const MAX_ZOOM_PERCENT: i32 = (MAX_ZOOM * 100.0) as i32;
const MIN_OPACITY_PERCENT: i32 = (MIN_OPACITY * 100.0) as i32;
const MAX_OPACITY_PERCENT: i32 = (MAX_OPACITY * 100.0) as i32;

pub(super) struct Editor {
    screen: Geometry,
    saved: Option<Position>,
    zoom: f32,
    opacity: f32,
    drag: Option<Drag>,
    error: Option<String>,
}

impl Editor {
    fn load() -> Self {
        let (saved, zoom, opacity, screen, error) = match placement::load_layout() {
            Ok((layout, screen)) => (
                Some(layout.position),
                layout.zoom,
                layout.opacity,
                screen,
                None,
            ),
            Err(err) => (
                None,
                Layout::default().zoom,
                Layout::default().opacity,
                Geometry::default(),
                Some(format!("无法读取悬浮窗外观 · {err}")),
            ),
        };
        Self {
            saved,
            zoom,
            opacity,
            screen,
            error,
            drag: None,
        }
    }

    pub(super) fn new(
        inputs: &mut HashMap<&'static str, Entity<WatchInput>>,
        cx: &mut Context<Dashboard>,
    ) -> Self {
        let editor = Self::load();
        let initial = editor.saved.unwrap_or_default();
        let numbers = [
            initial.offset_x,
            initial.y,
            (editor.zoom * 100.0).round() as i32,
            (editor.opacity * 100.0).round() as i32,
        ];
        for (key, n) in KEYS.into_iter().zip(numbers) {
            let input = cx.new(|cx| WatchInput::with_text("", &n.to_string(), cx));
            let owner = cx.weak_entity();
            input.update(cx, |i, _| i.set_submit_target(owner, key));
            cx.observe(&input, |d, _, cx| {
                if d.settings_open {
                    cx.notify();
                }
            })
            .detach();
            inputs.insert(key, input);
        }
        editor
    }
}

#[derive(Clone, Copy)]
struct Drag {
    anchor: (f32, f32),
    scale: f32,
}

impl Drag {
    // Preserve the point grabbed on the card. A click in the empty screen
    // instead centers the card on the click.
    fn start(
        screen: Geometry,
        pos: Position,
        scale: f32,
        pointer: (f32, f32),
        origin: (f32, f32),
    ) -> Self {
        let (left, top) = screen.origin(pos);
        let x = pointer.0 - left as f32 * scale;
        let y = pointer.1 - top as f32 * scale;
        let w = screen.card_w as f32 * scale;
        let h = screen.card_h as f32 * scale;
        let anchor =
            if (origin.0..=origin.0 + w).contains(&x) && (origin.1..=origin.1 + h).contains(&y) {
                (x, y)
            } else {
                (origin.0 + w / 2., origin.1 + h / 2.)
            };
        Self { anchor, scale }
    }

    fn position(self, screen: Geometry, pointer: (f32, f32)) -> Position {
        screen.at(
            ((pointer.0 - self.anchor.0) / self.scale).round() as i32,
            ((pointer.1 - self.anchor.1) / self.scale).round() as i32,
        )
    }
}

fn parse_px(raw: &str) -> Option<i32> {
    raw.trim()
        .replace(['−', '－'], "-")
        .replace('＋', "+")
        .parse()
        .ok()
}

impl Dashboard {
    pub(super) fn reload_position(&mut self, cx: &mut Context<Self>) {
        self.position = Editor::load();
        self.set_layout_inputs(self.position.saved.unwrap_or_default(), cx);
    }

    fn position_draft(&self, cx: &App) -> Option<Position> {
        let number = |key: &str| parse_px(&self.num_inputs.get(key)?.read(cx).text());
        Some(Position {
            offset_x: number(KEYS[0])?,
            y: number(KEYS[1])?,
        })
    }

    fn appearance_draft(&self, cx: &App) -> Option<(i32, i32)> {
        let number = |key: &str| parse_px(&self.num_inputs.get(key)?.read(cx).text());
        let zoom = number(KEYS[2])?.clamp(MIN_ZOOM_PERCENT, MAX_ZOOM_PERCENT);
        let opacity = number(KEYS[3])?.clamp(MIN_OPACITY_PERCENT, MAX_OPACITY_PERCENT);
        Some((zoom, opacity))
    }

    fn set_layout_inputs(&self, p: Position, cx: &mut Context<Self>) {
        let numbers = [
            p.offset_x,
            p.y,
            (self.position.zoom * 100.0).round() as i32,
            (self.position.opacity * 100.0).round() as i32,
        ];
        for (key, n) in KEYS.into_iter().zip(numbers) {
            let input = &self.num_inputs[key];
            let text = n.to_string();
            if input.read(cx).text() != text {
                input.update(cx, |i, cx| i.set_text_silent(&text, cx));
            }
        }
        cx.notify();
    }

    fn set_position_inputs(&self, p: Position, cx: &mut Context<Self>) {
        self.set_layout_inputs(p, cx);
    }

    fn save_position(&mut self, target: Position, cx: &mut Context<Self>) {
        let zoom_percent = (self.position.zoom * 100.0).round() as i32;
        let opacity_percent = (self.position.opacity * 100.0).round() as i32;
        self.save_layout_values(target, zoom_percent, opacity_percent, cx);
    }

    fn save_layout_values(
        &mut self,
        target: Position,
        zoom_percent: i32,
        opacity_percent: i32,
        cx: &mut Context<Self>,
    ) {
        let zoom_percent = zoom_percent.clamp(MIN_ZOOM_PERCENT, MAX_ZOOM_PERCENT);
        let opacity_percent = opacity_percent.clamp(MIN_OPACITY_PERCENT, MAX_OPACITY_PERCENT);
        let requested = Layout {
            position: target,
            zoom: zoom_percent as f32 / 100.0,
            opacity: opacity_percent as f32 / 100.0,
        };
        match placement::save_layout(requested) {
            Ok((saved, screen)) => {
                self.position.saved = Some(saved.position);
                self.position.zoom = saved.zoom;
                self.position.opacity = saved.opacity;
                self.position.screen = screen;
                self.position.error = None;
                self.set_layout_inputs(saved.position, cx);
            }
            Err(err) => {
                self.position.error = Some(format!("悬浮窗外观未保存 · {err}"));
                cx.notify();
            }
        }
    }

    pub(super) fn apply_position(&mut self, cx: &mut Context<Self>) {
        if let (Some(pos), Some((zoom, opacity))) =
            (self.position_draft(cx), self.appearance_draft(cx))
        {
            self.save_layout_values(pos, zoom, opacity, cx);
        }
    }

    fn reset_layout(&mut self, cx: &mut Context<Self>) {
        self.save_layout_values(Position::default(), 100, 100, cx);
    }

    fn drag_to(&mut self, mouse: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if let Some(drag) = self.position.drag {
            let pos = drag.position(self.position.screen, (mouse.x.into(), mouse.y.into()));
            if self.position_draft(cx) != Some(pos) {
                self.set_position_inputs(pos, cx);
            }
        }
    }

    pub(super) fn position_drag(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Layout refreshes can replay a move without a pressed button before
        // the actual mouse-up. Only a release should commit this gesture.
        if self.position.drag.is_some() && self.settings_open && e.dragging() {
            self.drag_to(e.position, cx);
        }
    }

    pub(super) fn position_release(
        &mut self,
        e: &MouseUpEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.position.drag.is_some() && self.settings_open {
            self.drag_to(e.position, cx);
            self.position.drag = None;
            self.apply_position(cx);
        }
    }

    fn position_preview(&self, pos: Position, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = self.position.screen;
        let scale =
            (252. / screen.screen_w.max(1) as f32).min(150. / screen.screen_h.max(1) as f32);
        let w = screen.screen_w as f32 * scale;
        let h = screen.screen_h as f32 * scale;
        let (x, y) = screen.origin(pos);
        let origin = Rc::new(Cell::new((0., 0.)));
        let painted = origin.clone();
        let dragging = self.position.drag.is_some();
        let grid = |vertical: bool, i: usize| {
            let d = div().absolute().bg(rgb(if vertical && i == 4 {
                0x387c80
            } else {
                0x1b2e44
            }));
            if vertical {
                d.left(px(w * i as f32 / 8.)).w(px(1.)).h_full()
            } else {
                d.top(px(h * i as f32 / 4.)).h(px(1.)).w_full()
            }
        };
        div()
            .flex_shrink_0()
            .rounded_lg()
            .p(px(4.))
            .bg(rgb(0x2b4059))
            .child(
                div()
                    .id("overlay-position-map")
                    .w(px(w))
                    .h(px(h))
                    .relative()
                    .overflow_hidden()
                    .cursor_pointer()
                    .bg(rgb(0x0a1525))
                    .rounded(px(4.))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, _, _| {
                                painted.set((f32::from(b.origin.x), f32::from(b.origin.y)));
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                    .children((1..4).map(|i| grid(false, i)))
                    .children((1..8).map(|i| grid(true, i)))
                    .child(
                        div()
                            .absolute()
                            .left(px(x as f32 * scale))
                            .top(px(y as f32 * scale))
                            .w(px(screen.card_w as f32 * scale))
                            .h(px(screen.card_h as f32 * scale))
                            .rounded(px(4.))
                            .overflow_hidden()
                            .border_1()
                            .border_color(rgb(MINT))
                            .bg(rgb(if dragging { 0x226257 } else { 0x184245 }))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(3.))
                            .children(
                                (0..3).map(|_| div().rounded_full().size(px(3.)).bg(rgb(MINT))),
                            ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                            d.position.drag = Some(Drag::start(
                                screen,
                                pos,
                                scale,
                                (e.position.x.into(), e.position.y.into()),
                                origin.get(),
                            ));
                            d.drag_to(e.position, cx);
                            cx.notify();
                        }),
                    ),
            )
    }

    fn position_axis(&self, axis: usize, cx: &mut Context<Self>) -> AnyElement {
        let step = |delta: i32| {
            move |d: &mut Dashboard, cx: &mut Context<Self>| {
                if let Some(mut p) = d.position_draft(cx) {
                    let component = if axis == 0 { &mut p.offset_x } else { &mut p.y };
                    *component = component.saturating_add(delta);
                    d.save_position(p, cx);
                }
            }
        };
        let id = 3810 + axis * 2;
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .w(px(AXIS_WIDTH))
            .gap_1p5()
            .child(
                div()
                    .text_size(px(13.))
                    .w(px(AXIS_LABEL_WIDTH))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_color(rgb(0xc9d9ec))
                    .child(if axis == 0 {
                        "水平偏移"
                    } else {
                        "顶部距离"
                    }),
            )
            .child(option("−".into(), id, false, step(-1), cx))
            .child(self.number_box(KEYS[axis], "px"))
            .child(option("+".into(), id + 1, false, step(1), cx))
            .into_any_element()
    }

    fn appearance_axis(&self, kind: usize, cx: &mut Context<Self>) -> AnyElement {
        let step = move |delta: i32| {
            move |d: &mut Dashboard, cx: &mut Context<Self>| {
                let Some((zoom, opacity)) = d.appearance_draft(cx) else {
                    return;
                };
                let (zoom, opacity) = if kind == 0 {
                    (zoom + delta, opacity)
                } else {
                    (zoom, opacity + delta)
                };
                let pos = d
                    .position_draft(cx)
                    .or(d.position.saved)
                    .unwrap_or_default();
                d.save_layout_values(pos, zoom, opacity, cx);
            }
        };
        let id = 3830 + kind * 2;
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .w(px(AXIS_WIDTH))
            .gap_1p5()
            .child(
                div()
                    .text_size(px(13.))
                    .w(px(AXIS_LABEL_WIDTH))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_color(rgb(0xc9d9ec))
                    .child(if kind == 0 {
                        "悬浮窗大小"
                    } else {
                        "不透明度"
                    }),
            )
            .child(option("−".into(), id, false, step(-5), cx))
            .child(self.number_box(KEYS[2 + kind], "%"))
            .child(option("+".into(), id + 1, false, step(5), cx))
            .into_any_element()
    }

    pub(super) fn position_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = self.position.screen;
        let draft = self.position_draft(cx);
        let appearance = self.appearance_draft(cx);
        let pos = screen.clamp(draft.or(self.position.saved).unwrap_or_default());
        let (status, color) = if let Some(message) = &self.position.error {
            (message.as_str(), C_RED)
        } else if draft.is_none() {
            ("请输入整数像素，水平偏移可为负数", C_RED)
        } else if appearance.is_none() {
            ("大小请输入60–150的整数，不透明度请输入25–100的整数", C_RED)
        } else if self.position.drag.is_some() {
            ("松开鼠标保存位置", MINT)
        } else if draft != Some(pos) {
            ("超出屏幕范围，应用后将贴近屏幕边缘", C_GOLD)
        } else if draft != self.position.saved
            || appearance
                != Some((
                    (self.position.zoom * 100.0).round() as i32,
                    (self.position.opacity * 100.0).round() as i32,
                ))
        {
            ("按 Enter 或点击「应用」保存", MINT)
        } else {
            (
                "拖动预览调整位置；大小60–150%，不透明度25–100%，均实时生效",
                C_MUTED,
            )
        };
        let heading = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(rgb(MINT)))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_size(px(16.))
                    .child("悬浮窗位置与外观"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(C_MUTED))
                    .child(format!("主屏  {} × {}", screen.screen_w, screen.screen_h)),
            );
        let actions = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_1p5()
            .child(option(
                "水平居中".into(),
                3820,
                false,
                move |d, cx| d.save_position(Position { offset_x: 0, ..pos }, cx),
                cx,
            ))
            .child(option(
                "恢复默认".into(),
                3821,
                false,
                |d, cx| d.reset_layout(cx),
                cx,
            ))
            .child(option(
                "应用".into(),
                3822,
                true,
                |d, cx| d.apply_position(cx),
                cx,
            ))
            .when(self.position.error.is_some(), |d| {
                d.child(option(
                    "重读".into(),
                    3823,
                    false,
                    |d, cx| d.reload_position(cx),
                    cx,
                ))
            });
        div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_5()
            .px_4()
            .py_3()
            .rounded_xl()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(EDGE))
            .child(self.position_preview(pos, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(heading)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_3()
                            .child(self.position_axis(0, cx))
                            .child(self.position_axis(1, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_3()
                            .child(self.appearance_axis(0, cx))
                            .child(self.appearance_axis(1, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(color))
                                    .child(status.to_owned()),
                            )
                            .child(actions),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn position_numbers_are_signed_integers_only() {
        assert_eq!(parse_px(" −42 "), Some(-42));
        assert_eq!(parse_px("＋20"), Some(20));
        for bad in ["", "-", "23.5", "2147483648"] {
            assert_eq!(parse_px(bad), None);
        }
    }
    #[test]
    fn map_click_drag_and_edges_use_visible_screen_pixels() {
        let screen = Geometry {
            screen_w: 2000,
            screen_h: 1000,
            card_w: 500,
            card_h: 200,
        };
        let p = Position::default();
        let drag = Drag::start(screen, p, 0.1, (119., 63.), (25., 50.));
        assert_eq!(drag.position(screen, (119., 63.)), p);
        assert_eq!(
            drag.position(screen, (109., 83.)),
            Position {
                offset_x: -100,
                y: 300
            }
        );
        let click = Drag::start(screen, p, 0.1, (125., 100.), (25., 50.));
        assert_eq!(
            click.position(screen, (125., 100.)),
            Position {
                offset_x: 0,
                y: 400
            }
        );
        assert_eq!(
            click.position(screen, (0., -50.)),
            Position {
                offset_x: -750,
                y: 0
            }
        );
        assert_eq!(
            click.position(screen, (500., 800.)),
            Position {
                offset_x: 750,
                y: 800
            }
        );
    }
}
