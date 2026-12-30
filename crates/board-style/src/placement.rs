//! Shared placement of the visible overlay card in primary-screen pixels.
//! The transparent halo is outside this rectangle.
use serde_json::Value;
use std::{
    fs,
    io::{self, ErrorKind, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

const CURRENT: &str = ".runtime/overlay.ini";
const LEGACY: &str = "3-战斗看板/overlay.ini";
pub const CARD_WIDTH: f32 = 470.;
pub const CARD_HEIGHT: f32 = 184.;
/// User-facing overlay size limits (fraction of the 470px design width).
pub const MIN_ZOOM: f32 = 0.60;
pub const MAX_ZOOM: f32 = 1.50;
/// Whole-window opacity limits. The UI presents these as integer percentages.
pub const MIN_OPACITY: f32 = 0.25;
pub const MAX_OPACITY: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub offset_x: i32,
    pub y: i32,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            offset_x: 0,
            y: 100,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub screen_w: i32,
    pub screen_h: i32,
    pub card_w: i32,
    pub card_h: i32,
}

impl Default for Geometry {
    fn default() -> Self {
        Self::primary(1.)
    }
}

impl Geometry {
    pub fn scaled(screen_w: i32, screen_h: i32, scale: f32, logical_height: f32) -> Self {
        Self::scaled_box(screen_w, screen_h, scale, CARD_WIDTH, logical_height)
    }

    /// Same primary-screen placement for compact overlay shapes whose width is
    /// narrower than the standard 470px card (for example a one-line summary).
    pub fn scaled_box(
        screen_w: i32,
        screen_h: i32,
        scale: f32,
        logical_width: f32,
        logical_height: f32,
    ) -> Self {
        Self {
            screen_w,
            screen_h,
            card_w: (logical_width * scale).round() as i32,
            card_h: (logical_height * scale).round() as i32,
        }
    }

    #[cfg(windows)]
    fn primary(zoom: f32) -> Self {
        #[link(name = "user32")]
        extern "system" {
            fn GetSystemMetrics(index: i32) -> i32;
            fn GetDpiForSystem() -> u32;
        }
        // SAFETY: these queries take no pointers. GPUI has already enabled
        // DPI awareness. Use the primary display even if the board was moved.
        let (w, h, dpi) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1), GetDpiForSystem()) };
        Self::scaled(
            w.max(1),
            h.max(1),
            dpi.max(96) as f32 / 96. * zoom,
            CARD_HEIGHT,
        )
    }

    #[cfg(not(windows))]
    fn primary(zoom: f32) -> Self {
        Self::scaled(1920, 1080, zoom, CARD_HEIGHT)
    }

    fn travel(self) -> (i32, i32) {
        (
            (self.screen_w - self.card_w).max(0),
            (self.screen_h - self.card_h).max(0),
        )
    }

    pub fn clamp(self, pos: Position) -> Position {
        let (x, y) = self.travel();
        let center = x / 2;
        Position {
            offset_x: pos.offset_x.clamp(-center, x - center),
            y: pos.y.clamp(0, y),
        }
    }

    pub fn origin(self, pos: Position) -> (i32, i32) {
        let p = self.clamp(pos);
        (self.travel().0 / 2 + p.offset_x, p.y)
    }

    pub fn at(self, left: i32, top: i32) -> Position {
        self.clamp(Position {
            offset_x: left.saturating_sub(self.travel().0 / 2),
            y: top,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub position: Position,
    pub zoom: f32,
    pub opacity: f32,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            position: Position::default(),
            zoom: 1.,
            opacity: 1.,
        }
    }
}

impl Layout {
    fn parse(v: &Value) -> io::Result<Self> {
        let map = v
            .as_object()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "overlay.ini 需要 JSON 对象"))?;
        let number = |key: &str, fallback: f64| {
            map.get(key).map_or(Ok(fallback), |v| {
                v.as_f64().ok_or_else(|| {
                    io::Error::new(
                        ErrorKind::InvalidData,
                        format!("overlay.ini 的 {key} 需要数值"),
                    )
                })
            })
        };
        // Legacy Tk's x and scale used different units. Leave them intact.
        let defaults = Position::default();
        Ok(Self {
            position: Position {
                offset_x: number("offset_x", defaults.offset_x.into())? as i32,
                y: number("y", defaults.y.into())? as i32,
            },
            zoom: number("zoom", 1.)?.clamp(MIN_ZOOM as f64, MAX_ZOOM as f64) as f32,
            opacity: number("opacity", 1.)?.clamp(MIN_OPACITY as f64, MAX_OPACITY as f64) as f32,
        })
    }

    pub fn load() -> Option<Self> {
        Self::parse(&read(Path::new(".")).ok()?).ok()
    }
}

fn read(root: &Path) -> io::Result<Value> {
    for name in [CURRENT, LEGACY] {
        match fs::read_to_string(root.join(name)) {
            Ok(text) => {
                return serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| {
                    io::Error::new(ErrorKind::InvalidData, format!("{name} 格式错误，{e}"))
                });
            }
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(Value::Object(Default::default()))
}

pub fn hotkey() -> Option<String> {
    let config = read(Path::new(".")).ok()?;
    config.get("hotkey")?.as_str().map(str::to_owned)
}

pub fn load() -> io::Result<(Position, Geometry)> {
    let (layout, geometry) = load_layout()?;
    Ok((layout.position, geometry))
}

/// Full saved appearance (position, scale and opacity) plus the matching screen geometry.
pub fn load_layout() -> io::Result<(Layout, Geometry)> {
    let mut layout = Layout::parse(&read(Path::new("."))?)?;
    let geometry = Geometry::primary(layout.zoom);
    layout.position = geometry.clamp(layout.position);
    Ok((layout, geometry))
}

pub fn save(position: Position) -> io::Result<(Position, Geometry)> {
    save_at(Path::new("."), position)
}

fn save_at(root: &Path, requested: Position) -> io::Result<(Position, Geometry)> {
    // Read again at commit time so a hotkey or appearance edited while the
    // settings page was open is preserved. Never write to the legacy file.
    let current = Layout::parse(&read(root)?)?;
    let (saved, geometry) = save_layout_at(
        root,
        Layout {
            position: requested,
            ..current
        },
    )?;
    Ok((saved.position, geometry))
}

/// Persist all user-adjustable overlay appearance fields atomically.
pub fn save_layout(requested: Layout) -> io::Result<(Layout, Geometry)> {
    save_layout_at(Path::new("."), requested)
}

fn save_layout_at(root: &Path, requested: Layout) -> io::Result<(Layout, Geometry)> {
    // Validate an existing broken file before touching it, and preserve unrelated
    // fields (hotkey, legacy keys, user annotations).
    let mut config = read(root)?;
    let _ = Layout::parse(&config)?;
    // Store whole percentages so the file, steppers and manual entries agree.
    let zoom_percent = (requested.zoom.clamp(MIN_ZOOM, MAX_ZOOM) * 100.0).round();
    let opacity_percent = (requested.opacity.clamp(MIN_OPACITY, MAX_OPACITY) * 100.0).round();
    let zoom = zoom_percent / 100.0;
    let opacity = opacity_percent / 100.0;
    let geometry_scale = Geometry::primary(zoom);
    let position = geometry_scale.clamp(requested.position);
    let saved = Layout {
        position,
        zoom,
        opacity,
    };
    config["offset_x"] = Value::from(position.offset_x);
    config["y"] = Value::from(position.y);
    config["zoom"] = Value::from(f64::from(zoom_percent) / 100.0);
    config["opacity"] = Value::from(f64::from(opacity_percent) / 100.0);

    let dir = root.join(".runtime");
    fs::create_dir_all(&dir)?;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let tmp = dir.join(format!(
        ".overlay-{}-{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create_new(&tmp)?;
    let commit = (|| -> io::Result<()> {
        serde_json::to_writer_pretty(&mut file, &config)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, root.join(CURRENT))
    })();
    if let Err(e) = commit {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    Ok((saved, geometry_scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn corners_center_and_extreme_coordinates_round_trip() {
        let screen = Geometry::scaled(1920, 1080, 1.25, CARD_HEIGHT);
        assert_eq!((screen.card_w, screen.card_h), (588, 230));
        assert_eq!(screen.origin(Position::default()), (666, 100));
        for width in [320, 1365, 1920, 3840] {
            for scale in [0.8, 1., 1.25, 1.3, 1.95, 2.6] {
                for height in [CARD_HEIGHT, 196., 216.] {
                    let g = Geometry::scaled(width, width * 9 / 16, scale, height);
                    let (max_x, max_y) = g.travel();
                    assert_eq!(g.origin(g.at(i32::MIN, i32::MIN)), (0, 0));
                    assert_eq!(g.origin(g.at(i32::MAX, i32::MAX)), (max_x, max_y));
                    for pos in [Position::default(), g.at(0, 0), g.at(max_x, max_y)] {
                        let (x, y) = g.origin(pos);
                        assert_eq!(g.at(x, y), g.clamp(pos));
                    }
                }
            }
        }
    }

    #[test]
    fn compact_shapes_keep_the_same_center_anchor_and_clamp_to_their_own_width() {
        let orb = Geometry::scaled_box(2000, 1000, 2., 68., 68.);
        assert_eq!((orb.card_w, orb.card_h), (136, 136));
        assert_eq!(orb.origin(Position::default()), (932, 100));
        assert_eq!(
            orb.origin(Position {
                offset_x: i32::MAX,
                y: 0
            }),
            (1864, 0)
        );
        let line = Geometry::scaled_box(2000, 1000, 1.25, 344., 42.);
        assert_eq!((line.card_w, line.card_h), (430, 53));
        assert_eq!(line.origin(Position::default()), (785, 100));
    }

    #[test]
    fn legacy_layout_preserves_units_and_ranges() {
        assert_eq!(
            Layout::parse(&json!({"x":958,"y":100,"scale":1.2})).unwrap(),
            Layout::default()
        );
        let l = Layout::parse(&json!({"zoom":1.25,"y":0,"offset_x":-55,"opacity":0.85})).unwrap();
        assert_eq!(
            (l.zoom, l.position.y, l.position.offset_x, l.opacity),
            (1.25, 0, -55, 0.85)
        );
        let l = Layout::parse(&json!({"zoom":9,"opacity":0})).unwrap();
        assert_eq!((l.zoom, l.opacity), (MAX_ZOOM, MIN_OPACITY));
        let l = Layout::parse(&json!({"zoom":0.1,"opacity":0.99})).unwrap();
        assert_eq!((l.zoom, l.opacity), (MIN_ZOOM, 0.99));
        assert!(Layout::parse(&json!({"zoom":"bad"})).is_err());
    }

    #[test]
    fn appearance_saves_scale_opacity_and_clamps_position_for_new_width() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("roco-layout-{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let original = json!({"offset_x":100,"y":80,"hotkey":"Ctrl+Alt+F9","other":[2,"测试"]});
        fs::create_dir(root.join(".runtime")).unwrap();
        fs::write(root.join(CURRENT), original.to_string()).unwrap();
        let (saved, g) = save_layout_at(
            &root,
            Layout {
                position: Position {
                    offset_x: 99999,
                    y: -5,
                },
                zoom: 1.35,
                opacity: 0.42,
            },
        )
        .unwrap();
        assert_eq!((saved.zoom, saved.opacity), (1.35, 0.42));
        assert_eq!(
            saved.position,
            g.clamp(Position {
                offset_x: 99999,
                y: -5
            })
        );
        let stored = read(&root).unwrap();
        assert_eq!(stored["zoom"], json!(1.35));
        assert_eq!(stored["opacity"], json!(0.42));
        assert_eq!(stored["hotkey"], json!("Ctrl+Alt+F9"));
        assert_eq!(stored["other"], json!([2, "测试"]));
        let parsed = Layout::parse(&stored).unwrap();
        assert_eq!(
            (parsed.zoom, parsed.opacity, parsed.position),
            (saved.zoom, saved.opacity, saved.position)
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn migration_and_repeated_saves_preserve_unrelated_fields() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("roco-placement-{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let old = root.join(LEGACY);
        let current = root.join(CURRENT);
        assert_eq!(
            Layout::parse(&read(&root).unwrap()).unwrap(),
            Layout::default()
        );
        fs::create_dir(old.parent().unwrap()).unwrap();
        let previous = json!({"x":25,"y":75,"hotkey":"Ctrl+Alt+F9","zoom":1.2,"opacity":0.75,"other":[2,"测试"]});
        let initial = format!("\u{feff}{previous}");
        fs::write(&old, &initial).unwrap();
        assert_eq!(read(&root).unwrap(), previous);
        let (saved, g) = save_at(
            &root,
            Position {
                offset_x: -55,
                y: 19,
            },
        )
        .unwrap();
        let mut expected = previous.clone();
        expected["offset_x"] = json!(saved.offset_x);
        expected["y"] = json!(saved.y);
        assert_eq!(read(&root).unwrap(), expected);
        assert_eq!(fs::read_to_string(&old).unwrap(), initial);
        expected["other"] = json!("edited");
        fs::write(&current, expected.to_string()).unwrap();
        let (corner, _) = save_at(
            &root,
            Position {
                offset_x: i32::MAX,
                y: i32::MAX,
            },
        )
        .unwrap();
        assert_eq!(corner, g.at(i32::MAX, i32::MAX));
        assert_eq!(read(&root).unwrap()["other"], "edited");
        for invalid in ["", "{", "null", r#"{"offset_x":"invalid"}"#] {
            fs::write(&current, invalid).unwrap();
            assert!(save_at(&root, Position::default()).is_err());
            assert_eq!(fs::read_to_string(&current).unwrap(), invalid);
        }
        fs::remove_file(&current).unwrap();
        fs::remove_file(&old).unwrap();
        fs::remove_dir(current.parent().unwrap()).unwrap();
        fs::remove_dir(old.parent().unwrap()).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
