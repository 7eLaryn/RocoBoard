//! Resolve the original local toolbox artwork when a saved tag omits its icon.
//! The server's usable path takes precedence, including newer toolbox assets.
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

pub fn key(tag: &Value) -> &str {
    let raw = tag
        .get("key")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or_else(|| tag.get("name").and_then(Value::as_str))
        .or_else(|| tag.as_str())
        .unwrap_or("");
    match raw {
        "异色" | "疑似异色" | "shiny_pred" => "shiny",
        "炫彩" | "七彩" => "colorful",
        "异色炫彩" => "shiny_colorful",
        "奇异" => "fantastic",
        "污染" | "梦魇" | "pollution" => "nightmare",
        "混血" | "hybrid" => "mixblood",
        _ => raw,
    }
}

/// One displayed mutation per pet. Preserve the original payload for diagnostics.
/// Imported snapshots can contain overlapping predictions and confirmed tags.
pub fn primary(tags: &[Value]) -> Option<&Value> {
    tags.iter()
        .filter(|tag| !key(tag).is_empty())
        .min_by_key(|tag| {
            let kind = key(tag);
            let predicted = tag
                .get("exact")
                .and_then(Value::as_bool)
                .map_or(kind == "shiny", |v| !v);
            let priority = match kind {
                "shiny_colorful" => 0,
                "shiny" => 1,
                "colorful" => 2,
                "fantastic" => 3,
                "nightmare" => 4,
                "mixblood" => 5,
                _ => 6,
            };
            (priority == 6, predicted, priority)
        })
}

pub fn for_row(row: &Value) -> Option<&Value> {
    primary(row.get("mutation_tags")?.as_array()?)
}

pub fn label(tag: &Value) -> Option<&str> {
    let kind = key(tag);
    if kind == "shiny" && tag.get("exact") != Some(&Value::Bool(true)) {
        return Some("疑似异色");
    }
    tag.get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .or(match kind {
            "shiny" => Some("异色"),
            "colorful" => Some("炫彩"),
            "shiny_colorful" => Some("异色炫彩"),
            "fantastic" => Some("奇异"),
            "nightmare" => Some("污染"),
            "mixblood" => Some("混血"),
            _ => None,
        })
}

fn original(kind: &str) -> Option<&'static str> {
    match kind {
        "shiny" => Some("static/img_yisetubian_png.webp"),
        "colorful" => Some("static/img_bolitubian_png.webp"),
        "shiny_colorful" => Some("static/img_yisexuancai_png.webp"),
        "fantastic" => Some("blood/img_qiyi_png.webp"),
        "nightmare" => Some("blood/img_wuran_png.webp"),
        // The toolbox has no dedicated mixblood asset. Keep its label.
        _ => None,
    }
}

fn local_file(rel: &str) -> Option<PathBuf> {
    let rel = rel.strip_prefix("icons/").unwrap_or(rel);
    if rel.is_empty()
        || rel.contains(':')
        || Path::new(rel)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return None;
    }
    ["resources/icons", "3-战斗看板/icons"]
        .into_iter()
        .map(|dir| Path::new(dir).join(rel))
        .find(|path| path.is_file())
}

fn resolve<T>(tag: &Value, mut find: impl FnMut(&str) -> Option<T>) -> Option<T> {
    let supplied = tag
        .get("icon")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty());
    supplied.and_then(&mut find).or_else(|| {
        let path = original(key(tag))?;
        if supplied.is_some_and(|p| p.strip_prefix("icons/").unwrap_or(p) == path) {
            return None;
        }
        find(path)
    })
}

pub fn icon(tag: &Value) -> Option<PathBuf> {
    resolve(tag, local_file)
}

pub fn filter_icon(kind: &str) -> Option<PathBuf> {
    original(kind).and_then(local_file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn missing_and_stale_paths_keep_the_original_symbols() {
        for (kind, end) in [
            ("shiny", "img_yisetubian_png.webp"),
            ("colorful", "img_bolitubian_png.webp"),
            ("shiny_colorful", "img_yisexuancai_png.webp"),
            ("fantastic", "img_qiyi_png.webp"),
            ("nightmare", "img_wuran_png.webp"),
            ("pollution", "img_wuran_png.webp"),
        ] {
            for detail in [
                json!({"key":kind}),
                json!({"key":kind,"icon":null}),
                json!({"key":kind,"icon":" "}),
                json!({"key":kind,"icon":"icons/old.webp"}),
            ] {
                assert!(resolve(&detail, |p| p.ends_with(end).then_some(())).is_some());
            }
        }
    }
    #[test]
    fn supplied_assets_win_and_unavailable_art_falls_back_to_text() {
        let t = json!({"key":"nightmare","icon":"icons/blood/replacement.webp"});
        assert_eq!(
            resolve(&t, |path| Some(path.to_owned())).as_deref(),
            Some("icons/blood/replacement.webp")
        );
        assert!(resolve::<()>(&t, |_| None).is_none());
        assert_eq!(label(&t), Some("污染"));
        assert_eq!(label(&json!({"key":"shiny"})), Some("疑似异色"));
        assert_eq!(label(&json!({"key":"shiny","exact":true})), Some("异色"));
        assert_eq!(key(&json!("污染")), "nightmare");
        assert!(original("mixblood").is_none());
        assert!(local_file("../Cargo.toml").is_none());
    }
    #[test]
    fn single_mutation_is_shared_by_the_icon_frame_and_filter() {
        let row =
            json!({"mutation_tags":[{"key":"shiny","exact":false},{"name":"污染","exact":true}]});
        let tag = for_row(&row).unwrap();
        assert_eq!(key(tag), "nightmare");
        assert_eq!(original(key(tag)), Some("blood/img_wuran_png.webp"));
        assert_eq!(
            crate::fx_mode(row["mutation_tags"].as_array().unwrap()),
            "nightmare"
        );
        assert_eq!(row["mutation_tags"].as_array().unwrap().len(), 2);
        assert_eq!(for_row(&json!({"mutation_tags":[{},null]})), None);
    }

    #[test]
    fn combined_variant_uses_its_one_dedicated_icon() {
        let row = json!({"mutation_tags":[{"key":"colorful","exact":true},{"key":"shiny_colorful","exact":true},{"key":"shiny","exact":true}]});
        let tag = for_row(&row).unwrap();
        assert_eq!(original(key(tag)), Some("static/img_yisexuancai_png.webp"));
        assert_eq!(label(tag), Some("异色炫彩"));
        assert_eq!(for_row(&json!({})), None);
        let single = json!({"mutation_tags":[{"key":"pollution"}]});
        assert_eq!(for_row(&single).and_then(label), Some("污染"));
    }
}
