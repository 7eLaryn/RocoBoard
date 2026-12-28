//! Dashboard framing depends on mutation and explicit user selection only.
use super::{type_color, C_GOLD};
pub use board_style::{animated as animates, rgb_hsla};
use gpui::Hsla;

pub struct CardEffect {
    pub border: Hsla,
    pub border_width: f32,
    pub rim: Option<gpui::AnyElement>,
}
pub fn card_effect(
    kind: &str,
    types: &[String],
    seconds: f32,
    zoom: f32,
    selected: bool,
) -> CardEffect {
    let decorated = kind != "none" && !selected;
    CardEffect {
        border: rgb_hsla(if selected { C_GOLD } else { 0x2a3b54 }, 1.),
        border_width: if decorated { 0. } else { zoom },
        rim: decorated.then(|| {
            let pair = [
                types.first().map(|s| type_color(s)).unwrap_or(0x72eacb),
                types.get(1).map(|s| type_color(s)).unwrap_or(0xffb454),
            ];
            board_style::surface(kind, pair, seconds, zoom, board_style::Surface::Grid)
        }),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn watch_hits_do_not_request_frames_or_emit_light() {
        for full in [false, true] {
            let row = serde_json::json!({"mutation_tags":[], "watch_eval":{"tracked":true, "full":full, "matched":3}});
            let kind = crate::visual_kind(&row);
            assert!(!animates(kind));
            let fx = card_effect(kind, &[], 1., 1., false);
            assert!(fx.rim.is_none());
            assert_eq!(fx.border, rgb_hsla(0x2a3b54, 1.));
        }
    }
    #[test]
    fn selected_card_retains_gold_outline() {
        let fx = card_effect("fantastic", &[], 0., 1., true);
        assert_eq!(fx.border, rgb_hsla(C_GOLD, 1.));
        assert!(fx.rim.is_none());
    }
}
