//! Overlay dimensions and fallback colors for missing type icons.
pub fn type_color(name: &str) -> u32 {
    match name {
        "火" => 0xff6a3d,
        "水" => 0x3da9ff,
        "草" => 0x55d66b,
        "冰" => 0x6bd8f2,
        "虫" => 0xa0d43c,
        "恶" => 0x9b5cc7,
        "光" => 0xffd45a,
        "幻" => 0xe879f0,
        "机械" => 0x91a9c4,
        "龙" => 0xf05a78,
        "萌" => 0xff83b8,
        "武" => 0xe98d4f,
        "翼" => 0x66d2f2,
        "幽" => 0x9a73ff,
        "毒" => 0xb56be0,
        "电" | "雷" => 0xffd23f,
        "地面" => 0xd9a15c,
        "岩" => 0xa9a08c,
        "普通" | "一般" => 0xa8b0ba,
        _ => 0x7ad3ff,
    }
}

// Transparent space for the outer glow. It is outside the original card and
// never consumes any of the area used for text or the previous encounter.
pub(super) const BLEED: f32 = 10.;

// Both native views use the same palette, thickness and zero-offset falloff.
pub(super) fn surface(kind: &str, pair: [u32; 2], seconds: f32, zoom: f32) -> gpui::AnyElement {
    board_style::surface(kind, pair, seconds, zoom, board_style::Surface::Overlay)
}
