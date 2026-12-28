//! Reusable native toggles and a four-stop page-size slider.
use super::*;
use gpui::{canvas, AnyElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
use std::cell::Cell;
use std::rc::Rc;

const SIZES: [usize; 4] = [12, 24, 36, 48];
const STEP: f32 = 52.;
const PAD: f32 = 12.;
fn page_size_at(x: f32) -> usize {
    SIZES[((x - PAD) / STEP).round().clamp(0., 3.) as usize]
}

pub fn toggle(
    id: &'static str,
    label: &'static str,
    on: bool,
    reduced: bool,
    action: impl Fn(&mut Dashboard, &mut Context<Dashboard>) + 'static,
    cx: &mut Context<Dashboard>,
) -> AnyElement {
    let handle = div()
        .absolute()
        .top(px(3.))
        .size(px(16.))
        .rounded_full()
        .bg(rgb(if on { 0x092927 } else { 0xe3ebf7 }));
    let handle = if reduced {
        handle
            .left(px(if on { 21. } else { 3. }))
            .into_any_element()
    } else {
        handle
            .with_animation(
                (id, usize::from(on)),
                Animation::new(Duration::from_millis(135)).with_easing(|x| 1. - (1. - x).powi(3)),
                move |d, p| d.left(px(3. + 18. * if on { p } else { 1. - p })),
            )
            .into_any_element()
    };
    div()
        .id(id)
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .h(px(30.))
        .flex_shrink_0()
        .text_size(px(13.))
        .text_color(rgb(0xc5d4e8))
        .whitespace_nowrap()
        .when(!label.is_empty(), |d| d.child(label))
        .child(
            div()
                .relative()
                .w(px(40.))
                .h(px(22.))
                .rounded_full()
                .flex_shrink_0()
                .bg(rgb(if on { MINT } else { 0x40536c }))
                .hover(move |s| s.bg(rgb(if on { 0x78ebd0 } else { 0x546987 })))
                .child(handle),
        )
        .on_click(cx.listener(move |d, _, _, cx| {
            action(d, cx);
            cx.notify();
        }))
        .into_any_element()
}
impl Dashboard {
    fn set_slider(&mut self, position: f32, cx: &mut Context<Self>) {
        let n = page_size_at(position);
        if n != self.page_size {
            self.page_size = n;
            self.reset_pages();
            self.persist_ui_prefs();
            cx.notify();
        }
    }
    pub(super) fn page_size_slider(&self, cx: &mut Context<Self>) -> AnyElement {
        let bounds = Rc::new(Cell::new(0.0));
        let track_x = bounds.clone();
        let x = SIZES.iter().position(|&n| n == self.page_size).unwrap_or(1) as f32 * STEP;
        let rail = div()
            .id("page-slider")
            .relative()
            .w(px(2. * PAD + 3. * STEP))
            .h(px(42.))
            .cursor_pointer()
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, _, _| track_x.set(f32::from(bounds.origin.x)),
                )
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .absolute()
                    .left(px(PAD))
                    .top(px(10.))
                    .w(px(3. * STEP))
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(0x344a64))
                    .child(div().h_full().rounded_full().w(px(x)).bg(rgb(MINT))),
            )
            .children(SIZES.into_iter().enumerate().map(|(i, n)| {
                let dx = i as f32 * STEP;
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(dx))
                    .w(px(PAD * 2.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .size(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .rounded_full()
                                    .size(px(if n == self.page_size { 16. } else { 7. }))
                                    .bg(rgb(if dx <= x { MINT } else { 0x698099 }))
                                    .when(n == self.page_size, |d| {
                                        d.border_2().border_color(rgb(0xd1fff3))
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(rgb(if n == self.page_size { MINT } else { C_MUTED }))
                            .child(n.to_string()),
                    )
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                    let x = bounds.get();
                    d.page_drag = Some(x);
                    d.set_slider(f32::from(e.position.x) - x, cx);
                }),
            );
        div()
            .flex()
            .items_center()
            .gap(px(15.))
            .child(rail)
            .child(
                div()
                    .w(px(48.))
                    .text_center()
                    .text_size(px(13.))
                    .text_color(rgb(MINT))
                    .child(format!("{} 张", self.page_size)),
            )
            .into_any_element()
    }
    pub(super) fn slider_drag(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(x) = self.page_drag {
            if e.dragging() && self.settings_open {
                self.set_slider(f32::from(e.position.x) - x, cx);
            } else {
                self.page_drag = None;
            }
        }
    }
    pub(super) fn slider_release(
        &mut self,
        _: &MouseUpEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.page_drag = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_clamps_and_snaps_to_each_tick() {
        for (i, size) in SIZES.into_iter().enumerate() {
            for offset in [-25., 0., 25.] {
                assert_eq!(page_size_at(PAD + i as f32 * STEP + offset), size);
            }
        }
        assert_eq!(page_size_at(-500.), 12);
        assert_eq!(page_size_at(900.), 48);
    }
}
