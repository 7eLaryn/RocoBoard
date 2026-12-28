//! Representative dashboard colors sampled from the actual type icon artwork.
//! No hand-picked hue table is used when the corresponding local icon decodes successfully.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const ICONS: [(&str, &str); 21] = [
    ("普通", "02"),
    ("一般", "02"),
    ("草", "03"),
    ("火", "04"),
    ("水", "05"),
    ("光", "06"),
    ("地", "08"),
    ("地面", "08"),
    ("冰", "09"),
    ("龙", "10"),
    ("电", "11"),
    ("雷", "11"),
    ("毒", "12"),
    ("虫", "13"),
    ("武", "14"),
    ("翼", "15"),
    ("萌", "16"),
    ("幽", "17"),
    ("恶", "18"),
    ("机械", "19"),
    ("幻", "20"),
];

fn fallback(name: &str) -> u32 {
    match name {
        "火" => 0xff7a4d,
        "水" => 0x4db2ff,
        "草" => 0x62dc7b,
        "冰" => 0x74dcf2,
        "虫" => 0xa6d94a,
        "恶" => 0xa66bce,
        "光" => 0xffd45a,
        "幻" => 0xe98cf2,
        "机械" => 0x99b1cc,
        "龙" => 0xf06b85,
        "萌" => 0xff94c4,
        "武" => 0xea9a60,
        "翼" => 0x78d6f2,
        "幽" => 0x9f80ff,
        "毒" => 0xbc7ae6,
        "电" | "雷" => 0xffd94f,
        "地面" | "地" => 0xdbaa6a,
        "岩" => 0xb2a998,
        "普通" | "一般" => 0xb0b9c4,
        _ => 0x7ad3ff,
    }
}

fn rgb_to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let l = (mx + mn) / 2.0;
    let d = mx - mn;
    let s = if d <= f64::EPSILON {
        0.0
    } else {
        d / (1.0 - (2.0 * l - 1.0).abs()).max(f64::EPSILON)
    };
    let h = if d <= f64::EPSILON {
        0.0
    } else if (mx - r).abs() < 1e-12 {
        ((g - b) / d).rem_euclid(6.0) / 6.0
    } else if (mx - g).abs() < 1e-12 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    (h, s, l)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(1.0) * 6.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = if hp < 1.0 {
        (c, x, 0.0)
    } else if hp < 2.0 {
        (x, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, x)
    } else if hp < 4.0 {
        (0.0, x, c)
    } else if hp < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c / 2.0;
    [
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Decode the WebP and choose the dominant saturated hue, then normalize it for readable text on dark cards.
pub fn extract_from_icon(path: &Path) -> Option<u32> {
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    // Histogram of hue (36 bins) weighted by chroma so white glyphs, outlines and transparent padding do not dominate.
    let bins = 36usize;
    let mut weight = vec![0.0f64; bins];
    let mut sum = vec![[0.0f64; 3]; bins];
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let p = img.get_pixel(x, y).0;
            let a = p[3] as f64 / 255.0;
            if a < 0.65 {
                continue;
            }
            let (r, g, b) = (
                p[0] as f64 / 255.0,
                p[1] as f64 / 255.0,
                p[2] as f64 / 255.0,
            );
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let delta = mx - mn;
            if mx < 0.12 || delta / mx.max(1e-6) < 0.24 {
                continue;
            }
            let (hue, _, _) = rgb_to_hsl(r, g, b);
            let bin = ((hue * bins as f64).floor() as usize).min(bins - 1);
            let wt = a * delta * (0.35 + 0.65 * mx);
            weight[bin] += wt;
            sum[bin][0] += r * wt;
            sum[bin][1] += g * wt;
            sum[bin][2] += b * wt;
        }
    }
    let peak = weight
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)?;
    if weight[peak] <= 0.0 {
        return None;
    }
    // Include adjacent bins to cover gradients without pulling in unrelated glyph colors.
    let mut rgb = [0.0f64; 3];
    let mut total = 0.0;
    for off in [-1isize, 0, 1] {
        let i = (peak as isize + off).rem_euclid(bins as isize) as usize;
        for c in 0..3 {
            rgb[c] += sum[i][c];
        }
        total += weight[i];
    }
    if total <= 0.0 {
        return None;
    }
    let (r, g, b) = (rgb[0] / total, rgb[1] / total, rgb[2] / total);
    let (mut hue, mut sat, light) = rgb_to_hsl(r, g, b);
    // Preserve sampled hue; gently normalize chroma/brightness so dark outlines or pastel highlights remain legible.
    sat = sat.clamp(0.46, 0.86);
    let light = light.clamp(0.60, 0.78);
    hue = hue.rem_euclid(1.0);
    let out = hsl_to_rgb(hue, sat, light);
    Some(((out[0] as u32) << 16) | ((out[1] as u32) << 8) | out[2] as u32)
}

fn icon_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(root) = std::env::var_os("ROCO_TEST_ROOT").filter(|root| !root.is_empty()) {
        let root = PathBuf::from(root);
        let native = root.join("resources/icons/filter");
        return if native.is_dir() {
            native
        } else {
            root.join("3-战斗看板/icons/filter")
        };
    }
    let rel = super::icons_root().join("filter");
    if rel.is_dir() {
        return rel;
    }
    #[cfg(not(test))]
    return rel;
    #[cfg(test)]
    {
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let native = project.join("resources/icons/filter");
        let runtime = project.join("../维护/运行环境/3-战斗看板/icons/filter");
        if native.is_dir() {
            native
        } else if runtime.is_dir() {
            runtime
        } else {
            project.join("../3-战斗看板/icons/filter")
        }
    }
}

fn cache() -> &'static HashMap<&'static str, u32> {
    static CACHE: OnceLock<HashMap<&'static str, u32>> = OnceLock::new();
    CACHE.get_or_init(|| {
        let mut map = HashMap::new();
        let dir = icon_dir();
        for (name, num) in ICONS {
            let path = dir.join(format!("ui_icon_species_{}_png.webp", num));
            let color = extract_from_icon(&path).unwrap_or_else(|| fallback(name));
            map.insert(name, color);
        }
        map
    })
}

pub fn color_for_name(name: &str) -> u32 {
    cache().get(name).copied().unwrap_or_else(|| fallback(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_art_uses_readable_colors() {
        assert_eq!(fallback("电"), fallback("雷"));
        assert_ne!(fallback("冰"), fallback("火"));
        assert!(extract_from_icon(Path::new("missing.webp")).is_none());
    }
    #[test]
    #[ignore = "requires optional local type icons"]
    fn sampled_type_colors_are_stable_and_icon_derived() {
        let icon = icon_dir().join("ui_icon_species_10_png.webp");
        assert!(
            icon.is_file(),
            "dragon icon fixture must exist at {}",
            icon.display()
        );
        let c = extract_from_icon(&icon).expect("decode dragon icon");
        assert_eq!(Some(c), extract_from_icon(&icon));
        // The hand-written old dragon color was 0xf06b85; sampled artwork must not simply echo the fallback table.
        assert_eq!(color_for_name("龙"), c);
        assert_ne!(
            color_for_name("龙"),
            fallback("龙"),
            "dragon text color comes from pixels, not the old static hue"
        );
        assert_eq!(color_for_name("地"), color_for_name("地面"));
        assert_eq!(color_for_name("电"), color_for_name("雷"));
        for (name, _) in ICONS {
            let c = color_for_name(name);
            println!("TYPE_COLOR {} = #{:06x}", name, c);
            assert!(c != 0x7ad3ff, "{name} unexpectedly fell back");
        }
    }
}
