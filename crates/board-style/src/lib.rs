//! Shared static watch markers and mutation-only border rendering.
use gpui::{
    canvas, fill, hsla, outline, point, px, rgb, size, AnyElement, Bounds, BoxShadow, ContentMask,
    Hsla, IntoElement, Pixels, Styled, Window,
};
use serde_json::Value;
use std::f32::consts::{FRAC_PI_2, TAU};

pub mod mutation;
pub mod placement;
pub mod watch;

// Keep the direction legible independently of color and the icon pack.
pub const NATURE_UP: u32 = 0x63e2a2;
pub const NATURE_DOWN: u32 = 0xff8b90;

pub fn nature_text(name: &str, up: bool) -> String {
    format!("{}{}", name.trim(), if up { '↑' } else { '↓' })
}

/// Size and voice share the same two percentile colors. A watch match never
/// changes either color, and an unrelated medal leaves the metric neutral.
pub fn measurement_colors(names: &[String]) -> (Option<u32>, Option<u32>) {
    let color = |high: &str, low: &str| {
        if names.iter().any(|name| name == high) {
            Some(0xffad66)
        } else if names.iter().any(|name| name == low) {
            Some(0xff92d2)
        } else {
            None
        }
    };
    (color("大块头", "小不点"), color("婉转声", "粗嗓门"))
}

pub fn fx_mode(tags: &[Value]) -> &'static str {
    let Some(tag) = mutation::primary(tags) else {
        return "none";
    };
    match mutation::key(tag) {
        "shiny" if tag["exact"] != true => "shiny_pred",
        "shiny" => "shiny",
        "shiny_colorful" => "shiny_colorful",
        "colorful" => "colorful",
        "fantastic" => "fantastic",
        "nightmare" => "nightmare",
        "mixblood" => "mixblood",
        _ => "none",
    }
}

pub fn nick_color_for_mode(mode: &str) -> u32 {
    match mode {
        "shiny_colorful" | "shiny" | "shiny_pred" | "colorful" => 0xffd483,
        "fantastic" => 0xeaf6ff,
        "nightmare" => 0xd0b0ff,
        _ => 0xf0f4f8,
    }
}

pub fn rgb_hsla(v: u32, alpha: f32) -> Hsla {
    Hsla::from(rgb(v)).opacity(alpha)
}
/// A watch match never replaces the original foreground or icon colors.
pub fn match_weight(normal: gpui::FontWeight, matched: bool) -> gpui::FontWeight {
    use gpui::FontWeight;
    if !matched {
        return normal;
    }
    if normal == FontWeight::BOLD {
        FontWeight::EXTRA_BOLD
    } else {
        FontWeight::BOLD
    }
}

/// Only mutations participate in rim animation. Watch status is intentionally
/// absent from both the paint and scheduling interfaces.
pub fn animated(kind: &str) -> bool {
    matches!(
        kind,
        "shiny" | "shiny_pred" | "colorful" | "shiny_colorful" | "mixblood" | "nightmare"
    )
}
#[derive(Clone, Copy, PartialEq, Debug)]
struct Light {
    edge: Hsla,
    halo: Hsla,
    strength: f32,
}

fn lighting(kind: &str, pair: [u32; 2], seconds: f32) -> Light {
    let color = |v: u32| Hsla::from(rgb(v));
    let wave = 0.5 - 0.5 * (TAU * seconds / 4.8).cos();
    let gold = color(0xffb02e);
    let (base, halo, amount) = match kind {
        "fantastic" => (color(0xeaf6ff), gold, 0.),
        "shiny" => (color(0xffcb62), gold, 0.78),
        "shiny_pred" => (color(0xd1a665), color(0xf6aa43), 0.48),
        "nightmare" => (color(0xc29bff), color(0xa567ff), 0.8),
        "mixblood" => {
            let tint = color(pair[0]).blend(color(pair[1]).opacity(wave));
            (tint.blend(color(0xffffff).opacity(0.22)), tint, 0.76)
        }
        "colorful" | "shiny_colorful" => {
            // Hue changes over time, never with the direction around the edge.
            let hue = (seconds / 14.4 + 0.51).rem_euclid(1.);
            let pearl = hsla(hue, 0.92, 0.74, 1.);
            let core = if kind == "shiny_colorful" {
                pearl.blend(color(0xffde87).opacity(0.4))
            } else {
                pearl
            };
            (core, hsla(hue, 0.96, 0.61, 1.), 0.84)
        }
        _ => {
            return Light {
                edge: color(0x668eaf),
                halo: color(0x5db9ff),
                strength: 0.34,
            }
        }
    };
    if kind == "fantastic" {
        return Light {
            edge: base,
            halo,
            strength: 0.,
        };
    }
    let white = color(0xfff9e6);
    Light {
        edge: base.blend(white.opacity(0.06 + 0.21 * wave)),
        halo,
        strength: amount * (0.76 + 0.24 * wave),
    }
}

// Quantize just once at the monitor DPI. A pulse changes light, never geometry.
fn edge_width(dpi: f32, zoom: f32) -> f32 {
    (2.2 * dpi * zoom).round().max(2.) / dpi
}

const FIVE: [u32; 5] = [0xff4d4d, 0xff9a3c, 0xffe14d, 0x4dff88, 0x4aaeff];

/// Split a rounded rectangle into five equal lengths along its centerline.
/// Used on the wide overlay where all splits land on straight edges.
fn breaks(w: f32, h: f32, r: f32) -> [f32; 4] {
    let horizontal = w - 2. * r;
    let vertical = h - 2. * r;
    let arc = FRAC_PI_2 * r;
    let step = (2. * (horizontal + vertical) + 4. * arc) / 5.;
    let bottom_start = horizontal + vertical + 2. * arc;
    [
        r + step,
        r + 2. * step - horizontal - arc,
        w - r - (3. * step - bottom_start),
        w - r - (4. * step - bottom_start),
    ]
}

fn grid_masks(w: f32, h: f32, r: f32) -> [(f32, f32, f32, f32, usize); 5] {
    let half = w / 2.;
    let arc = FRAC_PI_2 * r;
    let step = (2. * (w + h - 4. * r) + 4. * arc) / 5.;
    let x = (half - 0.5 * step).max(r);
    let y = (r + 1.5 * step - (half - r) - arc).clamp(r, h - r);
    [
        (x, 0., w - x, y, 0),
        (w - x, 0., w, y, 1),
        (half, y, w, h, 2),
        (0., y, half, h, 3),
        (0., 0., x, y, 4),
    ]
}

fn paint_five(win: &mut Window, b: Bounds<Pixels>, radius: f32, edge: f32) {
    let w = f32::from(b.size.width);
    let h = f32::from(b.size.height);
    // The overlay starts red at the first tangent. Near-square dashboard cards
    // instead center red at the top so that no split runs beyond a corner.
    let axis = h / 2.;
    let [a, y, c, d] = breaks(w, h, radius);
    let wide = [
        (radius, 0., a, axis, 0),
        (a, 0., w, y, 1),
        (w - radius, y, w, axis, 2),
        (c, axis, w, h, 2),
        (d, axis, c, h, 3),
        (0., axis, d, h, 4),
        (0., 0., radius, axis, 4),
    ];
    let balanced = grid_masks(w, h, radius);
    let masks: &[_] = if y < axis && d > radius && a < w - radius {
        &wide
    } else {
        &balanced
    };
    for &(x0, y0, x1, y1, i) in masks {
        let rect = Bounds::new(
            b.origin + point(px(x0), px(y0)),
            size(px(x1 - x0), px(y1 - y0)),
        );
        win.with_content_mask(Some(ContentMask { bounds: rect }), |win| {
            win.paint_quad(
                outline(b, rgb(FIVE[i]), Default::default())
                    .corner_radii(px(radius))
                    .border_widths(px(edge)),
            );
        });
    }
}

/// Grid cards have a 12px gap to share with their neighbors. Reserve the outer
/// six pixels per side and keep the inner light identical to the overlay.
pub const GRID_BLEED: f32 = 6.;
#[derive(Clone, Copy)]
pub enum Surface {
    Overlay,
    Grid,
}

pub fn surface(
    kind: &str,
    pair: [u32; 2],
    seconds: f32,
    zoom: f32,
    surface: Surface,
) -> AnyElement {
    let light = lighting(kind, pair, seconds);
    let fixed = kind == "fantastic";
    canvas(
        |_, _, _| (),
        move |b, _, win, _| {
            let dpi = win.scale_factor();
            let radius = match surface {
                Surface::Overlay => 12.,
                Surface::Grid => 14.,
            };
            let r = (radius * zoom * dpi).round() / dpi;
            if b.size.width <= px(2. * r) || b.size.height <= px(2. * r) {
                return;
            }
            let edge = edge_width(dpi, zoom);
            let radii = px(r).into();
            let glow = |strength: f32, blur: f32| {
                BoxShadow::new(
                    px(0.),
                    px(0.),
                    light.halo.opacity(strength * light.strength),
                )
                .blur_radius(px(blur * zoom))
            };
            if light.strength > 0. {
                // Both layers have zero offset. The short one defines the tube;
                // the longer one tapers out inside the transparent margin.
                let outer = |win: &mut Window, blur| {
                    win.paint_drop_shadows(b, radii, &[glow(0.46, blur), glow(0.64, 1.45)])
                };
                match surface {
                    Surface::Overlay => outer(win, 4.),
                    Surface::Grid => win.with_content_mask(
                        Some(ContentMask {
                            bounds: b.dilate(px(GRID_BLEED)),
                        }),
                        |win| outer(win, (3.2 / zoom).min(4.)),
                    ),
                }
            }
            win.paint_quad(fill(b, rgb(0x101b2c)).corner_radii(radii));
            if light.strength > 0. {
                win.paint_inset_shadows(
                    b,
                    radii,
                    &[
                        glow(0.42, 8.).spread_radius(px(edge)).inset(),
                        glow(0.40, 2.6).spread_radius(px(edge)).inset(),
                    ],
                );
            }
            if fixed {
                paint_five(win, b, r, edge);
            } else {
                win.paint_quad(
                    outline(b, light.edge, Default::default())
                        .corner_radii(radii)
                        .border_widths(px(edge)),
                );
            }
        },
    )
    .absolute()
    .left_0()
    .top_0()
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn size_and_voice_share_the_same_two_colors_independently() {
        let high = Some(0xffad66);
        let low = Some(0xff92d2);
        for (size, size_color) in [("大块头", high), ("小不点", low), ("完美无瑕", None)]
        {
            for (voice, voice_color) in [("婉转声", high), ("粗嗓门", low), ("伙伴", None)]
            {
                assert_eq!(
                    measurement_colors(&[voice.to_owned(), size.to_owned()]),
                    (size_color, voice_color)
                );
            }
        }
        assert_eq!(measurement_colors(&[]), (None, None));
    }

    #[test]
    fn matching_keeps_the_normal_weight_until_hit() {
        use gpui::FontWeight;
        for w in [
            FontWeight::NORMAL,
            FontWeight::MEDIUM,
            FontWeight::SEMIBOLD,
            FontWeight::BOLD,
        ] {
            assert_eq!(match_weight(w, false), w);
            assert!(match_weight(w, true).0 > w.0);
        }
    }
    #[test]
    fn balanced_masks_cover_square_and_wide_cards_without_gaps() {
        for z in [0.8, 1., 1.3] {
            for height in [248., 278.] {
                for width in [316., 350., 442., 520., 643.] {
                    let (w, h, r) = (width * z, height * z, 14. * z);
                    let masks = grid_masks(w, h, r);
                    let mut area = 0.;
                    for (i, &(l, t, right, bottom, label)) in masks.iter().enumerate() {
                        assert_eq!(label, i);
                        assert!(l >= 0. && t >= 0. && right <= w && bottom <= h);
                        assert!(right > l && bottom > t);
                        area += (right - l) * (bottom - t);
                        for &(x, y, x1, y1, _) in &masks[..i] {
                            assert!(x1 <= l || x >= right || y1 <= t || y >= bottom);
                        }
                    }
                    assert!((area - w * h).abs() < 0.1);
                }
            }
        }
    }
    #[test]
    fn predicted_shiny_stays_visually_distinct() {
        let predicted = fx_mode(&[serde_json::json!({"key":"shiny","exact":false})]);
        assert_eq!(predicted, "shiny_pred");
        for sec in [0., 1., 2., 3., 4.] {
            assert!(
                lighting(predicted, [0; 2], sec).strength < lighting("shiny", [0; 2], sec).strength
            );
        }
    }
    #[test]
    fn all_timed_mutations_change_in_unison_and_static_types_stay_idle() {
        for kind in [
            "shiny",
            "shiny_pred",
            "nightmare",
            "mixblood",
            "colorful",
            "shiny_colorful",
        ] {
            assert!(animated(kind));
            let pair = [0x82bfff, 0xdf99c3];
            let start = lighting(kind, pair, 0.);
            assert_ne!(start, lighting(kind, pair, 2.4));
            let cycle = lighting(kind, pair, 14.4);
            assert!((start.strength - cycle.strength).abs() < 0.0001);
        }
        assert!(!animated("none"));
        assert!(!animated("fantastic"));
    }
    #[test]
    fn aligned_rim_never_collapses_to_a_hairline() {
        for dpi in [1., 1.25, 1.5, 1.75, 2.] {
            for zoom in [0.8, 1., 1.3] {
                let physical = edge_width(dpi, zoom) * dpi;
                assert_eq!(physical.round(), physical);
                assert!(physical >= 2.);
                if dpi == 1.25 && zoom == 1. {
                    assert_eq!(physical, 3.);
                }
            }
        }
    }
    #[test]
    fn static_frame_and_five_balanced_segments_at_every_height() {
        for kind in ["none", "fantastic"] {
            assert_eq!(lighting(kind, [0; 2], 0.), lighting(kind, [0; 2], 3.));
        }
        assert_eq!(lighting("fantastic", [0; 2], 1.).strength, 0.);
        for h in [184., 216.] {
            let w = 470.;
            let r = 12.;
            let [a, y, c, d] = breaks(w, h, r);
            assert!(y > r && y < h / 2. && a < w - r && c < w - r && d > r);
            let arc = FRAC_PI_2 * r;
            let lengths = [
                a - r,
                w - r - a + arc + y - r,
                h - r - y + arc + w - r - c,
                c - d,
                d - r + arc + h - 2. * r + arc,
            ];
            for l in lengths {
                assert!((l - lengths[0]).abs() < 0.001);
            }
        }
    }
    #[test]
    fn emission_is_bounded_and_breathes_in_sync() {
        for kind in [
            "shiny",
            "shiny_pred",
            "nightmare",
            "mixblood",
            "colorful",
            "shiny_colorful",
        ] {
            let start = lighting(kind, [0x82bfff, 0xdf99c3], 0.);
            for frame in 0..360 {
                let lit = lighting(kind, [0x82bfff, 0xdf99c3], frame as f32 / 20.);
                assert!((0.35..=1.).contains(&lit.strength));
                assert!(lit.strength >= start.strength - 0.0001);
                assert!(
                    (lit.strength
                        - lighting(kind, [0x82bfff, 0xdf99c3], frame as f32 / 20. + 4.8).strength)
                        .abs()
                        < 0.0001
                );
            }
        }
    }
}
