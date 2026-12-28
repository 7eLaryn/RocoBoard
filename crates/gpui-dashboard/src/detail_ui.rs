//! Rich battle / out-of-battle detail drawer for the GPUI dashboard.
//! Mirrors the web drawer: portrait, six-stat radar, qualifications, bonus tags, medals,
//! battle metadata and raw JSON. Data comes from `/api/battle/<id>` on the Rust server.
use super::*;
use gpui::{canvas, point, px, PathBuilder};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone)]
struct StatItem {
    name: String,
    value: Option<f64>,
    talent: f64,
}
fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_i64().map(|x| x as f64))
}
fn pct(v: Option<f64>) -> String {
    v.map(|x| format!("{:.1}%", x))
        .unwrap_or_else(|| "—".into())
}
fn clean_num(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v)
    } else {
        format!("{:.1}", v)
    }
}

fn art_map() -> &'static HashMap<String, Vec<String>> {
    static MAP: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut out = HashMap::new();
        for path in [
            "resources/tables/images.json",
            "4-协议分析/提取记录/config/tables/images.json",
        ] {
            let Some(Value::Object(obj)) = std::fs::read_to_string(path)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            else {
                continue;
            };
            for (id, v) in obj {
                let names = ["p", "ps"]
                    .iter()
                    .filter_map(|key| v.get(*key)?.as_str())
                    .filter(|s| !s.is_empty() && !s.contains(['/', '\\', ':']))
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                if !names.is_empty() {
                    out.entry(id).or_insert(names);
                }
            }
        }
        out
    })
}
fn portrait_path(id: &str, head_icon: &str) -> Option<PathBuf> {
    let art_dir = PathBuf::from("resources/petart");
    if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) {
        let direct = art_dir.join(format!("{id}.webp"));
        if direct.is_file() {
            return Some(direct);
        }
        if let Some(names) = art_map().get(id) {
            for name in names {
                let file = format!("JL_{name}.webp");
                for path in [art_dir.join(&file), icon_path(&format!("Pet256/{file}"))] {
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }
    let head = icon_path(head_icon);
    head.is_file().then_some(head)
}

fn identifier(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) if n.is_f64() => n.as_f64().map(clean_num),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        _ => None,
    }
}
fn collect_stats(detail: Option<&Value>, row: &Value) -> Vec<StatItem> {
    let mut out: Vec<StatItem> = Vec::new();
    let raw = detail.and_then(|d| d.pointer("/units/0/raw"));
    if let Some(arr) = raw
        .and_then(|r| r.get("stat_list"))
        .and_then(Value::as_array)
    {
        for s in arr {
            let name = s
                .get("name")
                .and_then(Value::as_str)
                .or_else(|| s.get("key").and_then(Value::as_str))
                .unwrap_or("");
            if name.is_empty() {
                continue;
            }
            let value = s
                .get("base")
                .and_then(num)
                .or_else(|| s.get("value").and_then(num));
            let talent = s
                .get("talent")
                .and_then(num)
                .or_else(|| s.get("bonus").and_then(num))
                .unwrap_or(0.0);
            out.push(StatItem {
                name: name.to_string(),
                value,
                talent,
            });
        }
    }
    if out.is_empty() {
        let attrs = detail
            .and_then(|d| d.pointer("/caught/pet/attributes"))
            .and_then(Value::as_object);
        if let Some(a) = attrs {
            for (key, name) in [
                ("hp", "生命"),
                ("attack", "物攻"),
                ("defense", "物防"),
                ("spAttack", "魔攻"),
                ("spDefense", "魔防"),
                ("speed", "速度"),
            ] {
                if let Some(v) = a.get(key) {
                    let value = v.get("base").and_then(num).or_else(|| num(v));
                    let raw_talent = v.get("talent").and_then(num).unwrap_or(0.0);
                    let scaled = if raw_talent > 10. {
                        raw_talent / 6.
                    } else {
                        raw_talent
                    };
                    let talent = ((scaled * 10.).round() / 10.).clamp(0., 10.);
                    out.push(StatItem {
                        name: name.to_string(),
                        value,
                        talent,
                    });
                }
            }
        }
    }
    if out.is_empty() {
        for (name, v) in bonus_items(row) {
            out.push(StatItem {
                name,
                value: None,
                talent: v.unwrap_or(0) as f64,
            });
        }
    }
    out
}

fn radar_chart(stats: &[StatItem]) -> gpui::AnyElement {
    const ORDER: [&str; 6] = ["生命", "魔攻", "魔防", "速度", "物防", "物攻"];

    let seq = ORDER
        .iter()
        .map(|&name| {
            stats
                .iter()
                .find(|s| s.name == name || (name == "物防" && s.name == "防御"))
                .cloned()
                .unwrap_or_else(|| StatItem {
                    name: name.to_string(),
                    value: None,
                    talent: 0.0,
                })
        })
        .collect::<Vec<_>>();
    let n = seq.len();
    let complete = seq.iter().all(|s| s.value.is_some());
    if seq.iter().all(|s| s.value.is_none()) {
        return div()
            .h(px(264.))
            .flex()
            .flex_col()
            .gap_2()
            .items_center()
            .justify_center()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(C_MUTED))
                    .child("暂无六维数据"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(C_MUTED))
                    .child("获取精灵资质后显示雷达图"),
            )
            .into_any_element();
    }
    let top = seq
        .iter()
        .filter_map(|s| s.value)
        .fold(0.0f64, f64::max)
        .max(1.0);
    let max_v = 100.0f64.max((top * 1.15 / 50.0).ceil() * 50.0);
    let w = 302.0f32;
    let h = 282.0f32;
    let cx = w / 2.;
    let cy = h / 2.;
    let radius = 82.0f32;
    let label_r = 116.0f32;
    let pt = |i: usize, r: f32| -> (f32, f32) {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * 2.0 * std::f32::consts::PI / n as f32;
        (cx + ang.cos() * r, cy + ang.sin() * r)
    };
    let rings_geo: Vec<Vec<(f32, f32)>> = [0.25f32, 0.5, 0.75, 1.0]
        .iter()
        .map(|k| (0..n).map(|i| pt(i, radius * k)).collect())
        .collect();
    let axes_geo: Vec<((f32, f32), (f32, f32))> =
        (0..n).map(|i| ((cx, cy), pt(i, radius))).collect();
    // Never turn a missing stat into a real zero or remove its axis.
    let data_geo: Vec<(f32, f32)> = seq
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let v = s.value.unwrap_or(0.0).clamp(0.0, max_v) / max_v;
            pt(i, radius * v as f32)
        })
        .collect();
    let dots: Vec<_> = data_geo
        .iter()
        .zip(&seq)
        .filter_map(|(p, s)| s.value.map(|_| *p))
        .collect();
    let chart = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let abs = |(x, y): (f32, f32)| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
            for ring in &rings_geo {
                let pts: Vec<_> = ring.iter().map(|p| abs(*p)).collect();
                let mut b = PathBuilder::stroke(px(1.0));
                b.add_polygon(&pts, true);
                if let Ok(path) = b.build() {
                    window.paint_path(path, hsla(0.58, 0.35, 0.36, 0.64));
                }
            }
            for (a, b) in &axes_geo {
                let mut pb = PathBuilder::stroke(px(1.0));
                pb.move_to(abs(*a));
                pb.line_to(abs(*b));
                if let Ok(path) = pb.build() {
                    window.paint_path(path, hsla(0.58, 0.34, 0.38, 0.64));
                }
            }
            if complete {
                let poly: Vec<_> = data_geo.iter().map(|p| abs(*p)).collect();
                let mut fill = PathBuilder::fill();
                fill.add_polygon(&poly, true);
                if let Ok(path) = fill.build() {
                    window.paint_path(path, hsla(0.47, 0.72, 0.54, 0.23));
                }
                let mut outline = PathBuilder::stroke(px(2.2));
                outline.add_polygon(&poly, true);
                if let Ok(path) = outline.build() {
                    window.paint_path(path, hsla(0.46, 0.76, 0.65, 0.97));
                }
            }
            for &(x, y) in &dots {
                let r = 3.2;
                let pts = vec![
                    abs((x, y - r)),
                    abs((x + r, y)),
                    abs((x, y + r)),
                    abs((x - r, y)),
                ];
                let mut dot = PathBuilder::fill();
                dot.add_polygon(&pts, true);
                if let Ok(path) = dot.build() {
                    window.paint_path(path, hsla(0.46, 0.85, 0.82, 1.0));
                }
            }
        },
    )
    .size_full();
    let mut labels: Vec<gpui::AnyElement> = Vec::new();
    for (i, s) in seq.iter().enumerate() {
        let (lx, ly) = pt(i, label_r);
        let top_px = ly - 20.;
        let val = match s.value {
            Some(v) => format!(
                "{}{}",
                clean_num(v),
                if s.talent > 0.0 {
                    format!(" +{}", clean_num(s.talent))
                } else {
                    String::new()
                }
            ),
            None if s.talent > 0. => format!("— +{}", clean_num(s.talent)),
            None => "—".into(),
        };
        let mut label_nodes: Vec<gpui::AnyElement> = Vec::new();
        label_nodes.push(
            div()
                .flex()
                .items_center()
                .gap_1()
                .children(stat_icon(&s.name).map(|p| img(p).size(px(16.))))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(rgb(0xb6c9df))
                        .child(s.name.clone()),
                )
                .into_any_element(),
        );
        label_nodes.push(
            div()
                .text_size(px(13.5))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(if s.talent > 0.0 { C_GOLD } else { C_FG }))
                .child(val)
                .into_any_element(),
        );
        labels.push(
            div()
                .absolute()
                .left(px(lx - 39.0))
                .top(px(top_px))
                .w(px(78.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(0.))
                .children(label_nodes)
                .into_any_element(),
        );
    }
    let mut ring_labels: Vec<gpui::AnyElement> = Vec::new();
    for k in [0.25f32, 0.5, 0.75, 1.0] {
        let y = cy - radius * k - 7.0;
        ring_labels.push(
            div()
                .absolute()
                .left(px(cx + 4.0))
                .top(px(y))
                .text_size(px(10.5))
                .text_color(rgb(0x7794a9))
                .child(format!("{:.0}", max_v * k as f64))
                .into_any_element(),
        );
    }
    div()
        .relative()
        .w(px(w))
        .h(px(h))
        .flex_shrink_0()
        .child(chart)
        .children(labels)
        .children(ring_labels)
        .into_any_element()
}

fn medal_entries(detail: Option<&Value>, row: &Value) -> Vec<(String, String)> {
    // Some installations supply a name without a texture. A shortened icon
    // array is not positionally aligned, so resolve explicit pairs first.
    let icons = str_list(row, "medals");
    let names = medal_names(row);
    let mut out: Vec<_> = names
        .iter()
        .filter(|n| !n.is_empty())
        .map(|n| (n.clone(), String::new()))
        .collect();
    let detail = detail.unwrap_or(&Value::Null);
    let mut orphan_icons = Vec::new();
    for items in [
        row.get("medal_items"),
        detail.pointer("/caught/medal_items"),
        detail.pointer("/units/0/raw/medal_items"),
        detail.pointer("/units/0/raw/medals"),
    ]
    .into_iter()
    .flatten()
    {
        let list = items
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(items));
        for item in list {
            let icon = item["icon"].as_str().unwrap_or_default();
            let name = item["name"].as_str().unwrap_or_default();
            if name.is_empty() {
                if !icon.is_empty() {
                    orphan_icons.push(icon);
                }
            } else if let Some((_, prev)) = out.iter_mut().find(|(n, _)| n == name) {
                if prev.is_empty() {
                    *prev = icon.to_string();
                }
            } else {
                out.push((name.to_string(), icon.to_string()));
            }
        }
    }
    if names.len() == icons.len() {
        for (name, icon) in names.iter().zip(&icons) {
            if let Some((_, prev)) = out.iter_mut().find(|(n, _)| n == name) {
                if prev.is_empty() {
                    *prev = icon.clone();
                }
            }
        }
    }
    for icon in icons.iter().map(String::as_str).chain(orphan_icons) {
        if icon.is_empty() || out.iter().any(|(_, i)| i == icon) {
            continue;
        }
        if let Some((_, prev)) = out.iter_mut().find(|(_, i)| i.is_empty()) {
            *prev = icon.to_string();
        } else {
            out.push((format!("奖牌 {}", out.len() + 1), icon.to_string()));
        }
    }
    out
}
fn mini_button<F>(
    label: &'static str,
    id: usize,
    action: F,
    cx: &mut Context<Dashboard>,
) -> gpui::AnyElement
where
    F: Fn(&mut Dashboard) + 'static,
{
    div()
        .id(("detail-btn", id))
        .cursor_pointer()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(0x1a2a3d))
        .border_1()
        .border_color(rgb(0x304864))
        .text_sm()
        .text_color(rgb(0xaec8e3))
        .hover(move |s| s.bg(rgb(0x223850)).border_color(rgb(0x466686)))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            action(this);
            cx.notify();
        }))
        .into_any_element()
}

fn info_box(label: &'static str, value: gpui::AnyElement) -> gpui::AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .flex_wrap()
        .gap_1()
        .min_h(px(42.))
        .border_t_1()
        .border_color(rgb(0x28394f))
        .child(
            div()
                .text_size(px(12.5))
                .text_color(rgb(C_MUTED))
                .child(label),
        )
        .child(
            div()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(C_FG))
                .child(value),
        )
        .into_any_element()
}

fn metric(
    label: &'static str,
    value: String,
    percentile: Option<f64>,
    color: Option<u32>,
) -> gpui::AnyElement {
    info_box(
        label,
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().text_color(rgb(color.unwrap_or(C_FG))).child(value))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(color.unwrap_or(0x89bbea)))
                    .child(pct(percentile)),
            )
            .into_any_element(),
    )
}
fn info_text(label: &'static str, value: String) -> gpui::AnyElement {
    info_box(label, div().child(value).into_any_element())
}
fn heading(title: String) -> gpui::AnyElement {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_size(px(14.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(0xc8dbee))
                .child(title),
        )
        .child(div().flex_1().h(px(1.)).bg(linear_gradient(
            90.,
            linear_color_stop(rgb(0x27374b), 0.),
            linear_color_stop(hsla(0.59, 0.25, 0.18, 0.0), 1.0),
        )))
        .into_any_element()
}
fn kv_line(label: &'static str, value: String) -> gpui::AnyElement {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(px(108.))
                .flex_shrink_0()
                .text_sm()
                .text_color(rgb(C_MUTED))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .text_sm()
                .text_color(rgb(0xd8e3ef))
                .child(value),
        )
        .into_any_element()
}

/// Modal right-side drawer. Renders immediately from the slim row while the full payload loads.
pub fn detail_drawer(
    detail: Option<&Value>,
    row: &Value,
    loading: bool,
    error: Option<&str>,
    raw_open: bool,
    cx: &mut Context<Dashboard>,
) -> gpui::AnyElement {
    let mode = mode_of(row);
    let nick = nick_color(mode);
    let record_id = s(row, "id");
    let raw = detail.and_then(|d| d.pointer("/units/0/raw"));
    let species = raw
        .and_then(|r| r.get("species_name"))
        .and_then(Value::as_str)
        .or_else(|| {
            detail
                .and_then(|d| d.pointer("/species"))
                .and_then(Value::as_str)
        })
        .map(str::to_string)
        .unwrap_or_else(|| s(row, "species"));
    let species = if species.is_empty() || species == "—" {
        detail
            .and_then(|d| d.get("species_candidates"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" / ")
            })
            .filter(|x| !x.is_empty())
            .unwrap_or_else(|| "未知".into())
    } else {
        species
    };
    let level = raw
        .and_then(|r| r.get("level"))
        .and_then(Value::as_i64)
        .or_else(|| row.get("level").and_then(Value::as_i64));
    let gender = raw
        .and_then(|r| r.get("gender_text"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|x| !x.is_empty())
        .unwrap_or_else(|| s(row, "gender"));
    let gcol = if gender.contains('♀') {
        0xff8de0
    } else if gender.contains('♂') {
        C_BLUE
    } else {
        C_MUTED
    };
    let gid = raw
        .and_then(|r| r.get("gid"))
        .and_then(identifier)
        .or_else(|| row.get("gid").and_then(identifier))
        .unwrap_or_else(|| "—".into());
    let ts = detail
        .and_then(|d| d.get("ts"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| s(row, "ts"));
    let is_wild = b(row, "outside_capture") || record_id.starts_with("wild-");
    let kind_pill = if is_wild {
        "战外捕捉"
    } else {
        "战斗记录"
    };

    let header = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_2()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(rgb(0x263750))
        .bg(linear_gradient(
            100.,
            linear_color_stop(rgb(0x16323c), 0.),
            linear_color_stop(rgb(0x132036), 1.),
        ))
        .child(
            div()
                .flex_shrink_0()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(rgb(0x1d464b))
                .text_xs()
                .text_color(rgb(0x79ecd2))
                .child(kind_pill),
        )
        .child(
            div()
                .min_w(px(0.))
                .truncate()
                .text_size(px(20.))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(nick))
                .child(species.clone()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_base()
                .text_color(rgb(gcol))
                .child(gender.clone()),
        )
        .children(level.map(|lv| {
            div()
                .text_sm()
                .text_color(rgb(0xb5c5da))
                .child(format!("Lv.{lv}"))
        }))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_right()
                .text_size(px(13.))
                .text_color(rgb(0x9eb6cd))
                .child(if gid == "—" {
                    ts.clone()
                } else {
                    format!("No.{}  ·  {}", gid, ts)
                }),
        )
        .child(
            div()
                .id("close-detail")
                .cursor_pointer()
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_lg()
                .bg(rgb(0x182536))
                .border_1()
                .border_color(rgb(0x2e435d))
                .text_base()
                .text_color(rgb(0xb8c9dc))
                .hover(|s| s.bg(rgb(0x25384e)))
                .child("✕")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_detail();
                    cx.notify();
                })),
        );

    let body: gpui::AnyElement = if let Some(d) = detail {
        let r = raw.unwrap_or(&Value::Null);
        let u = d
            .get("units")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .unwrap_or(&Value::Null);
        let cap = d.get("caught").unwrap_or(&Value::Null);
        let stats = collect_stats(Some(d), row);
        let types = r
            .get("type_names")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| str_list(row, "types"));
        let type_icons = r
            .get("type_icons")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| str_list(row, "type_icons"));
        let mutation = [d, row, r]
            .into_iter()
            .find_map(board_style::mutation::for_row);
        let pet_id = cap
            .pointer("/pet/base_conf_id")
            .and_then(identifier)
            .or_else(|| r.get("base_conf_id").and_then(identifier))
            .unwrap_or_default();
        let head_icon = r
            .get("head_icon")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .or_else(|| row.get("head_icon").and_then(Value::as_str))
            .unwrap_or("");
        let art = portrait_path(&pet_id, head_icon);
        let arts = if let Some(p) = art {
            img(p)
                .size(px(190.))
                .object_fit(gpui::ObjectFit::Contain)
                .into_any_element()
        } else {
            div()
                .size(px(118.))
                .rounded_full()
                .bg(rgb(0x173a44))
                .border_1()
                .border_color(rgb(0x316465))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(46.))
                .text_color(rgb(0x74e7cc))
                .child(species.chars().next().unwrap_or('？').to_string())
                .into_any_element()
        };
        // Each type name uses its own icon-sampled colour; separators in combined card labels are white.
        let mut left_tags: Vec<gpui::AnyElement> = Vec::new();
        for (i, name) in types.iter().enumerate() {
            let mut t = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_lg()
                .bg(rgb(0x16202d))
                .border_1()
                .border_color(rgb(0x26374b))
                .text_size(px(12.5))
                .text_color(rgb(type_color(name)))
                .child(name.clone());
            if let Some(icon) = type_icons.get(i).filter(|icon| icon_path(icon).is_file()) {
                t = t.child(img(icon_path(icon)).size(px(18.)));
            }
            left_tags.push(t.into_any_element());
        }
        if let Some(t) = mutation {
            let nm = board_style::mutation::label(t).unwrap_or("突变");
            let color = t
                .get("color")
                .and_then(Value::as_str)
                .and_then(hex_color)
                .unwrap_or(0xf0c53b);
            let mut chip = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_lg()
                .bg(rgb(0x172332))
                .border_1()
                .border_color(effects::rgb_hsla(color, 0.62))
                .text_size(px(12.5))
                .text_color(rgb(color))
                .child(nm.to_string());
            if let Some(icon) = board_style::mutation::icon(t) {
                chip = chip.child(img(icon).size(px(20.)).flex_shrink_0());
            }
            left_tags.push(chip.into_any_element());
        }
        if cap.as_object().map(|o| !o.is_empty()).unwrap_or(false) {
            left_tags.push(
                div()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .bg(rgb(0x173c2c))
                    .border_1()
                    .border_color(rgb(0x2f7657))
                    .text_size(px(12.5))
                    .text_color(rgb(0x8ef0b0))
                    .child("已捕捉")
                    .into_any_element(),
            );
        }
        let mut hero_lines: Vec<gpui::AnyElement> = Vec::new();
        if let Some(x) = d
            .get("dice_text")
            .and_then(Value::as_str)
            .filter(|x| !x.is_empty())
        {
            hero_lines.push(
                div()
                    .text_sm()
                    .text_color(rgb(0xf0d07e))
                    .child(x.to_string())
                    .into_any_element(),
            );
        }
        if let Some(x) = d
            .get("longqi_text")
            .and_then(Value::as_str)
            .filter(|x| !x.is_empty())
        {
            hero_lines.push(
                div()
                    .text_sm()
                    .text_color(rgb(0x9fd7ff))
                    .child(x.to_string())
                    .into_any_element(),
            );
        }

        let left = div()
            .flex_basis(px(210.))
            .flex_grow_1()
            .min_w(px(192.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(rgb(0x294153))
            .bg(linear_gradient(
                150.,
                linear_color_stop(rgb(0x193649), 0.),
                linear_color_stop(rgb(0x121e31), 1.),
            ))
            .child(
                div()
                    .relative()
                    .size(px(190.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .absolute()
                            .size(px(168.))
                            .rounded_full()
                            .border_1()
                            .border_color(hsla(0.48, 0.55, 0.68, 0.20))
                            .bg(hsla(0.49, 0.55, 0.57, 0.045)),
                    )
                    .child(arts),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_1p5()
                    .children(left_tags),
            )
            .children(hero_lines);

        // Radar + qualifications/bonus tags.
        let radar = radar_chart(&stats);
        let mut bonus_tags: Vec<gpui::AnyElement> = Vec::new();
        for s in stats.iter().filter(|s| s.talent > 0.0) {
            let mut tag = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_lg()
                .bg(rgb(0x1c2b42))
                .border_1()
                .border_color(rgb(0x2c3f58))
                .text_size(px(13.))
                .text_color(rgb(0xdce6f2));
            if let Some(p) = stat_icon(&s.name) {
                tag = tag.child(img(p).size(px(19.)));
            }
            tag = tag.child(s.name.clone()).child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(C_GOLD))
                    .child(format!("+{}", clean_num(s.talent))),
            );
            bonus_tags.push(tag.into_any_element());
        }
        if bonus_tags.is_empty() {
            for (name, val) in bonus_items(row) {
                let mut tag = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .bg(rgb(0x1c2b42))
                    .border_1()
                    .border_color(rgb(0x2c3f58))
                    .text_size(px(13.))
                    .text_color(rgb(0xdce6f2));
                if let Some(p) = stat_icon(&name) {
                    tag = tag.child(img(p).size(px(19.)));
                }
                tag = tag.child(name.clone());
                if let Some(v) = val {
                    tag = tag.child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(rgb(C_GOLD))
                            .child(format!("+{}", v)),
                    );
                }
                bonus_tags.push(tag.into_any_element());
            }
        }
        let bonus_panel = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2p5()
            .rounded_xl()
            .bg(rgb(0x141f32))
            .border_1()
            .border_color(rgb(0x263750))
            .children(if bonus_tags.is_empty() {
                vec![div()
                    .text_sm()
                    .text_color(rgb(C_DIM))
                    .child("无")
                    .into_any_element()]
            } else {
                bonus_tags
            });

        let middle = div()
            .flex_basis(px(318.))
            .flex_grow_1()
            .min_w(px(306.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_xl()
            .border_1()
            .border_color(rgb(0x263750))
            .bg(rgb(0x101c2e))
            .child(radar);
        let mut corr = Vec::with_capacity(2);
        for (key, up) in [("nature_up", true), ("nature_down", false)] {
            if let Some(stat) =
                watch_view::nature_stat(&r[key]).or_else(|| watch_view::nature_stat(&row[key]))
            {
                corr.push(watch_view::nature_term(stat, up).into_any_element());
            }
        }
        if corr.is_empty() {
            corr.push(div().text_color(rgb(C_MUTED)).child("—").into_any_element());
        }
        let nature_name = r
            .get("nature_name")
            .and_then(Value::as_str)
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| s(row, "nature"));
        let hnum = r
            .get("height")
            .and_then(num)
            .or_else(|| row.get("height").and_then(num));
        let wnum = r
            .get("weight")
            .and_then(num)
            .or_else(|| row.get("weight").and_then(num));
        let vnum = r
            .get("voice")
            .and_then(num)
            .or_else(|| row.get("voice").and_then(num));
        let height_txt = hnum
            .map(|x| format!("{:.2} m", x / 100.0))
            .unwrap_or_else(|| "—".into());
        let weight_txt = wnum
            .map(|x| format!("{:.3} kg", x / 1000.0))
            .unwrap_or_else(|| "—".into());
        let voice_txt = vnum.map(clean_num).unwrap_or_else(|| "—".into());
        let hp_txt = match (u.get("hp").and_then(num), u.get("hp_max").and_then(num)) {
            (Some(h), Some(m)) => format!("{} / {}", clean_num(h), clean_num(m)),
            (Some(h), None) => clean_num(h),
            _ => "—".into(),
        };

        let (size_color, voice_color) = highlights(row);
        let percentile = |key: &str| {
            r.get(key)
                .and_then(num)
                .or_else(|| row.get(key).and_then(num))
        };
        let right = div()
            .flex_basis(px(242.))
            .flex_grow_1()
            .min_w(px(222.))
            .flex()
            .flex_col()
            .justify_between()
            .px_3()
            .py_2()
            .rounded_xl()
            .border_1()
            .border_color(rgb(0x263750))
            .bg(rgb(0x141f32))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pb_2()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(C_MUTED))
                            .child("性格"),
                    )
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(0x75e3cc))
                            .child(nature_name),
                    ),
            )
            .child(info_box(
                "性格修正",
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(corr)
                    .into_any_element(),
            ))
            .child(metric(
                "身高",
                height_txt,
                percentile("height_pct"),
                size_color,
            ))
            .child(metric(
                "体重",
                weight_txt,
                percentile("weight_pct"),
                size_color,
            ))
            .child(metric(
                "声音",
                voice_txt,
                percentile("voice_pct"),
                voice_color,
            ))
            .child(info_text("血量", hp_txt));
        let hero = div()
            .flex()
            .flex_wrap()
            .gap_3()
            .flex_shrink_0()
            .child(left)
            .child(middle)
            .child(right);
        let medals = medal_entries(Some(d), row);
        let medal_cards: Vec<gpui::AnyElement> = if medals.is_empty() {
            vec![div()
                .text_sm()
                .text_color(rgb(C_DIM))
                .child("无")
                .into_any_element()]
        } else {
            medals
                .iter()
                .map(|(name, icon)| {
                    let mut card = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_1p5()
                        .rounded_lg()
                        .bg(rgb(0x1c2b42))
                        .border_1()
                        .border_color(rgb(0x24354a))
                        .text_sm()
                        .text_color(rgb(0xdbe5f0));
                    if !icon.is_empty() && icon_path(icon).is_file() {
                        card = card.child(img(icon_path(icon)).size(px(42.)).flex_shrink_0());
                    }
                    card.child(name.clone()).into_any_element()
                })
                .collect()
        };
        let medal_panel = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_xl()
            .bg(rgb(0x141f32))
            .border_1()
            .border_color(rgb(0x263750))
            .children(medal_cards);

        let join_list = |v: Option<&Value>| -> String {
            v.and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default()
        };
        let candidates = {
            let x = join_list(d.get("species_candidates"));
            if x.is_empty() {
                join_list(r.get("species_candidates"))
            } else {
                x
            }
        };
        let shield_name = d
            .pointer("/shield_break/name")
            .and_then(Value::as_str)
            .unwrap_or("—")
            .to_string();
        let matched_by = cap
            .get("matched_by")
            .and_then(Value::as_str)
            .unwrap_or("—")
            .to_string();
        let conf = r
            .get("conf_id")
            .and_then(num)
            .map(clean_num)
            .unwrap_or_else(|| "—".into());
        let base = r
            .get("base_conf_id")
            .and_then(num)
            .map(clean_num)
            .unwrap_or_else(|| "—".into());
        let plain = d
            .get("plain_len")
            .and_then(num)
            .map(clean_num)
            .unwrap_or_else(|| "—".into());
        let rev = d
            .get("rev")
            .and_then(num)
            .map(clean_num)
            .unwrap_or_else(|| "—".into());
        let mut info_rows = vec![
            kv_line("记录 ID", record_id.clone()),
            kv_line("精灵 GID", gid.clone()),
            kv_line("conf / base", format!("{} / {}", conf, base)),
            kv_line(
                "候选",
                if candidates.is_empty() {
                    "—".into()
                } else {
                    candidates
                },
            ),
            kv_line("捕捉判定", matched_by),
            kv_line("包长 / rev", format!("{} / {}", plain, rev)),
        ];
        if is_wild {
            info_rows.push(kv_line(
                "捕获时间",
                format!("{} · {}", ts, hms_epoch(d, "captured_at")),
            ));
        } else {
            info_rows.push(kv_line("破盾真身", shield_name));
            info_rows.push(kv_line(
                "开始 / 结束",
                format!(
                    "{} / {}",
                    hms_epoch(d, "started_at"),
                    hms_epoch(d, "ended_at")
                ),
            ));
        }
        let info_panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_2p5()
            .rounded_xl()
            .bg(rgb(0x141f32))
            .border_1()
            .border_color(rgb(0x263750))
            .children(info_rows);

        let mut utility: Vec<gpui::AnyElement> = Vec::new();
        utility.push(
            div()
                .id("copy-record-id")
                .cursor_pointer()
                .px_3()
                .py_1()
                .rounded_md()
                .bg(rgb(0x1a2a3d))
                .border_1()
                .border_color(rgb(0x304864))
                .text_sm()
                .text_color(rgb(0xaec8e3))
                .hover(|s| s.bg(rgb(0x223850)).border_color(rgb(0x466686)))
                .child("复制 ID")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(record_id.clone()));
                    this.control_msg = Some("已复制记录 ID".into());
                    cx.notify();
                }))
                .into_any_element(),
        );
        let raw_label = if raw_open {
            "收起原始 JSON"
        } else {
            "查看原始 JSON"
        };
        utility.push(mini_button(
            raw_label,
            8102,
            |this| this.detail_raw_open = !this.detail_raw_open,
            cx,
        ));
        utility.push(div().flex_1().into_any_element());
        utility.push(mini_button(
            "关闭详情",
            8103,
            |this| this.close_detail(),
            cx,
        ));

        let raw_view: Option<gpui::AnyElement> = if raw_open {
            let pretty = serde_json::to_string_pretty(d).unwrap_or_default();
            let mut chars = pretty.chars();
            let mut shown: String = chars.by_ref().take(20000).collect();
            if chars.next().is_some() {
                shown.push_str("\n… 已显示前 20,000 个字符");
            }
            Some(
                div()
                    .id("detail-raw-json")
                    .w_full()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .p_3()
                    .rounded_xl()
                    .bg(rgb(0x080d14))
                    .border_1()
                    .border_color(rgb(0x263750))
                    .font_family("Consolas")
                    .text_size(px(11.5))
                    .text_color(rgb(0xa9bdd2))
                    .child(shown)
                    .into_any_element(),
            )
        } else {
            None
        };

        let mut body_nodes: Vec<gpui::AnyElement> = Vec::new();
        if let Some(ws) = watch_view::detail_section(row) {
            body_nodes.push(ws);
        }
        body_nodes.push(hero.into_any_element());
        body_nodes.push(heading("属性加成".into()));
        body_nodes.push(bonus_panel.into_any_element());
        body_nodes.push(heading(format!("奖牌  ·  {}", medals.len())));
        body_nodes.push(medal_panel.into_any_element());
        body_nodes.push(heading(if is_wild {
            "捕捉信息".into()
        } else {
            "战斗信息".into()
        }));
        body_nodes.push(info_panel.into_any_element());
        body_nodes.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .children(utility)
                .into_any_element(),
        );
        if let Some(rv) = raw_view {
            body_nodes.push(rv);
        }
        div()
            .id("detail-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .children(body_nodes)
            .into_any_element()
    } else {
        let (msg, color) = if loading {
            ("读取中…".to_string(), C_MUTED)
        } else {
            (error.unwrap_or("无法读取详情").to_string(), 0xf29a9a)
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .text_color(rgb(color))
            .child(div().text_lg().child(msg))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(C_DIM))
                    .child(record_id.clone()),
            )
            .into_any_element()
    };

    div()
        .id("detail-drawer")
        .occlude()
        .w(px(884.))
        .max_w(gpui::relative(1.))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded_l(px(18.))
        .bg(linear_gradient(
            180.,
            linear_color_stop(rgb(0x101c2e), 0.),
            linear_color_stop(rgb(0x0b1220), 1.),
        ))
        .border_l_1()
        .border_color(rgb(0x2d4058))
        .shadow(vec![BoxShadow::new(
            px(-20.),
            px(0.),
            hsla(0.60, 0.50, 0.025, 0.62),
        )
        .blur_radius(px(50.))
        .spread_radius(px(0.))])
        .child(header)
        .child(body)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stats_prefer_caught_raw_values_and_fall_back_to_attributes() {
        let row = json!({});
        let detail = json!({"units":[{"raw":{"stat_list":[
            {"name":"物攻","base":99,"talent":10.0},{"name":"生命","base":143,"talent":0.0}
        ]}}]});
        let s = collect_stats(Some(&detail), &row);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].name, "物攻");
        assert_eq!(s[0].value, Some(99.0));
        assert_eq!(s[0].talent, 10.0);
        let attrs = json!({"caught":{"pet":{"attributes":{"hp":{"base":143,"talent":2},"speed":{"base":100,"talent":9}}}}});
        let s2 = collect_stats(Some(&attrs), &row);
        assert_eq!(s2.len(), 2);
        assert_eq!(s2[0].name, "生命");
        assert_eq!(s2[1].talent, 9.0);
        let attrs = json!({"caught":{"pet":{"attributes":{"hp":{"talent":60}}}}});
        assert_eq!(collect_stats(Some(&attrs), &row)[0].talent, 10.0);
    }

    #[test]
    fn preserve_partial_medal_metadata_and_large_identifiers() {
        let d = json!({"caught":{"medal_items":[{"icon":"a.webp"},{"name":"大块头","icon":"a.webp"},{"icon":"b.webp"}]}});
        let row = json!({"medal_names":["大块头","小不点"]});
        let entries = medal_entries(Some(&d), &row);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|(n, _)| n == "小不点"));
        assert!(entries.iter().any(|(_, i)| i == "b.webp"));
        assert_eq!(identifier(&json!(u64::MAX)), Some(u64::MAX.to_string()));
    }
    #[test]
    fn medals_merge_slim_pairs_with_object_or_array_details_without_duplicates() {
        let row = json!({"medals":["icons/medal/a.webp","icons/medal/b.webp"],"medal_names":["大块头","婉转声"]});
        let detail = json!({"caught":{"medal_items":{"name":"轻风之息","icon":"icons/medal/c.webp"}},
            "units":[{"raw":{"medals":[{"name":"大块头","icon":"icons/medal/a.webp"}]}}]});
        let m = medal_entries(Some(&detail), &row);
        let names: Vec<&str> = m.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(names, vec!["大块头", "婉转声", "轻风之息"]);
        let arr = json!({"caught":{"medal_items":[{"name":"甲","icon":"i/a"},{"name":"乙","icon":"i/b"}]}});
        assert_eq!(medal_entries(Some(&arr), &json!({})).len(), 2);
    }
}
