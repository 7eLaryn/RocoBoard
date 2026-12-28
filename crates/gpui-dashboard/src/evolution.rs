//! Local species/evolution-chain catalog for the lock/watch editor.
//! Primary catalog is the reviewed toolbox handbook (`api_handbook.json`, including form names);
//! explicit seasonal evolution chains (`api_handbook-seasons.json`) are merged with petbase `e`
//! families. Internal/test/boss petbase rows outside the handbook are never search candidates.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

struct EvolutionIndex {
    names: Vec<String>,
    groups: Vec<Vec<String>>,
    by_name: HashMap<String, Vec<usize>>,
}

fn catalog_root() -> PathBuf {
    #[cfg(test)]
    {
        if let Some(root) = std::env::var_os("ROCO_TEST_ROOT").filter(|root| !root.is_empty()) {
            return PathBuf::from(root);
        }
        let project = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        if project.join("resources/tables").is_dir() {
            return project;
        }
        let runtime = project.join("../维护/运行环境");
        if runtime.join("4-协议分析").is_dir() {
            return runtime;
        }
        if project.join("../4-协议分析").is_dir() {
            return project.join("..");
        }
    }
    PathBuf::from(".")
}

fn valid_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 24 {
        None
    } else {
        Some(name.to_string())
    }
}

fn index() -> &'static EvolutionIndex {
    static IDX: OnceLock<EvolutionIndex> = OnceLock::new();
    IDX.get_or_init(|| {
        let mut names: Vec<String> = Vec::new();
        let mut allowed: HashSet<String> = HashSet::new();
        // 1) Authoritative current-species catalog from the toolbox data board's Pokédex snapshot.
        let root = catalog_root();
        let handbook_txt =
            std::fs::read_to_string(toolbox_client::compat::handbook_path(&root, false)).ok();
        if let Some(v) =
            handbook_txt.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            if let Some(entries) = v.get("handbook").and_then(|x| x.as_array()) {
                for e in entries {
                    if let Some(n) = e.get("name").and_then(|x| x.as_str()).and_then(valid_name) {
                        if allowed.insert(n.clone()) {
                            names.push(n);
                        }
                    }
                    if let Some(forms) = e.get("forms").and_then(|x| x.as_array()) {
                        for f in forms {
                            if let Some(n) =
                                f.get("name").and_then(|x| x.as_str()).and_then(valid_name)
                            {
                                if allowed.insert(n.clone()) {
                                    names.push(n);
                                }
                            }
                        }
                    }
                }
            }
        }
        let catalog_loaded = !names.is_empty();
        let mut raw_groups: Vec<Vec<String>> = Vec::new();
        // 2) Explicit evolution chains with stage order from the toolbox seasonal handbook data.
        let seasons_txt =
            std::fs::read_to_string(toolbox_client::compat::handbook_path(&root, true)).ok();
        if let Some(v) =
            seasons_txt.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            if let Some(seasons) = v.get("seasons").and_then(|x| x.as_array()) {
                for season in seasons {
                    for chain in season
                        .get("chains")
                        .and_then(|x| x.as_array())
                        .into_iter()
                        .flatten()
                    {
                        let mut members: Vec<String> = Vec::new();
                        for f in chain
                            .get("forms")
                            .and_then(|x| x.as_array())
                            .into_iter()
                            .flatten()
                        {
                            if let Some(n) =
                                f.get("name").and_then(|x| x.as_str()).and_then(valid_name)
                            {
                                if (!catalog_loaded || allowed.contains(&n))
                                    && !members.contains(&n)
                                {
                                    members.push(n);
                                }
                            }
                        }
                        if members.len() > 1 {
                            raw_groups.push(members);
                        }
                    }
                }
            }
        }
        // 3) Full petbase `e` families, filtered through the current handbook catalog. Sort by stage so
        // low forms come first regardless of JSON object ordering.
        let mut by_chain: HashMap<i64, Vec<(i64, i64, String)>> = HashMap::new();
        let primary = root.join("resources/tables/petbase.json");
        let petbase_txt = std::fs::read_to_string(if primary.is_file() {
            primary
        } else {
            root.join("4-协议分析/提取记录/config/tables/petbase.json")
        })
        .ok();
        if let Some(serde_json::Value::Object(obj)) =
            petbase_txt.and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        {
            for (id, e) in obj {
                let Some(name) = e.get("n").and_then(|x| x.as_str()).and_then(valid_name) else {
                    continue;
                };
                if !catalog_loaded && allowed.insert(name.clone()) {
                    names.push(name.clone());
                }
                if catalog_loaded && !allowed.contains(&name) {
                    continue;
                }
                if let Some(chain) = e.get("e").and_then(|x| x.as_i64()).filter(|x| *x > 0) {
                    let stage = e.get("s").and_then(|x| x.as_i64()).unwrap_or(i64::MAX);
                    let num_id = id.parse::<i64>().unwrap_or(i64::MAX);
                    by_chain
                        .entry(chain)
                        .or_default()
                        .push((stage, num_id, name));
                }
            }
        }
        for entries in by_chain.values_mut() {
            entries.sort();
            let mut members: Vec<String> = Vec::new();
            for (_, _, n) in entries.iter() {
                if !members.contains(n) {
                    members.push(n.clone());
                }
            }
            if members.len() > 1 {
                raw_groups.push(members);
            }
        }
        // Deduplicate identical families coming from both explicit season chains and petbase.
        let mut seen_groups: HashSet<String> = HashSet::new();
        let mut groups: Vec<Vec<String>> = Vec::new();
        for g in raw_groups {
            let mut key_parts = g.clone();
            key_parts.sort();
            let key = key_parts.join("\u{1f}");
            if seen_groups.insert(key) {
                groups.push(g);
            }
        }
        names.sort();
        names.dedup();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (gi, g) in groups.iter().enumerate() {
            for n in g {
                by_name.entry(n.clone()).or_default().push(gi);
            }
        }
        EvolutionIndex {
            names,
            groups,
            by_name,
        }
    })
}

/// All species names belonging to any evolution family containing `name` (includes `name` itself).
pub fn chain_members(name: &str) -> Vec<String> {
    let idx = index();
    let mut out = vec![name.to_string()];
    if let Some(groups) = idx.by_name.get(name) {
        for gi in groups {
            for n in &idx.groups[*gi] {
                if !out.contains(n) {
                    out.push(n.clone());
                }
            }
        }
    }
    out
}

/// Search suggestions. While nothing is selected the search is deliberately broad: captured
/// matches first, then any petbase name containing the query plus true chain siblings of each hit.
/// Once `selected` is non-empty, candidates are locked to the first selected species' complete
/// evolution family and the search text is ignored, so low stages whose names lack the typed
/// characters (e.g. 千 → 千棘盔 also exposes 海盔虫/刺盔虫) remain selectable.
pub fn suggestions(query: &str, captured: &[String], selected: &[String]) -> Vec<String> {
    let q = query.trim().to_lowercase();
    if let Some(anchor) = selected.first() {
        return chain_members(anchor);
    }
    if q.is_empty() {
        return captured.to_vec();
    }
    let idx = index();
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |name: &str, out: &mut Vec<String>| {
        if seen.insert(name.to_string()) {
            out.push(name.to_string());
        }
    };
    // Broad search before any selection: captured matches first, then every substring hit.
    for c in captured {
        if c.to_lowercase().contains(&q) {
            push(c, &mut out);
        }
    }
    let mut matched: Vec<&String> = idx
        .names
        .iter()
        .filter(|n| n.to_lowercase().contains(&q))
        .collect();
    matched.sort_by_key(|n| {
        let low = n.to_lowercase();
        let rank = if low == q {
            0
        } else if low.starts_with(&q) {
            1
        } else {
            2
        };
        (rank, low.chars().count(), low.clone())
    });
    for name in &matched {
        // Keep the matched name near its own chain siblings.
        push(name, &mut out);
        if let Some(groups) = idx.by_name.get(*name) {
            for gi in groups {
                let mut siblings = idx.groups[*gi].clone();
                siblings.sort_by_key(|n| if n == *name { 0usize } else { 1usize });
                for s in siblings {
                    push(&s, &mut out);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captured_search_and_manual_anchor_work_without_any_tables() {
        let captured = vec!["A test".to_string(), "B test".to_string()];
        assert_eq!(suggestions("", &captured, &[]), captured);
        assert_eq!(
            suggestions("a TEST", &captured, &[]).first(),
            captured.first()
        );
        assert_eq!(suggestions("B", &captured, &captured[..1]), captured[..1]);
    }

    #[test]
    #[ignore = "requires optional local handbook and evolution tables"]
    fn handbook_catalog_and_all_stages_of_qianjikui_are_present_and_clean() {
        let idx = index();
        let baseline: serde_json::Value =
            serde_json::from_str(include_str!("../../../compat/toolbox.json")).unwrap();
        let expected = &baseline["localChecks"];
        assert_eq!(
            expected["searchableNames"],
            idx.names.len(),
            "official handbook names plus forms"
        );
        assert_eq!(
            expected["evolutionFamilies"],
            idx.groups.len(),
            "merged explicit and petbase evolution families"
        );
        for name in [
            "疾光千兽",
            "千棘盔",
            "千棘海针",
            "海盔虫",
            "刺盔虫",
            "小翼龙",
            "翼龙",
        ] {
            assert!(
                idx.names.iter().any(|x| x == name),
                "handbook catalog missing {name}"
            );
        }
        for junk in ["首领-千棘盔", "测试AI鸭吉吉1", "被污染的摇铃魔偶"] {
            assert!(
                !idx.names.iter().any(|x| x == junk),
                "internal petbase row leaked: {junk}"
            );
        }
        let qian = chain_members("千棘盔");
        assert_eq!(qian.first().map(String::as_str), Some("千棘盔"));
        for stage in ["海盔虫", "刺盔虫", "千棘海针"] {
            assert!(
                qian.iter().any(|x| x == stage),
                "missing stage {stage}: {qian:?}"
            );
        }
        assert!(
            !qian.iter().any(|x| x == "疾光千兽"),
            "another 千-family must stay separate"
        );
        assert_eq!(
            qian.len(),
            4,
            "two duplicate petbase ids represent one visible chain: {qian:?}"
        );
        assert_eq!(chain_members("小翼龙"), vec!["小翼龙", "翼龙"]);
        assert_eq!(chain_members("翼龙"), vec!["翼龙", "小翼龙"]);
        assert_eq!(chain_members("不存在的精灵"), vec!["不存在的精灵"]);
    }

    #[test]
    #[ignore = "requires optional local handbook and evolution tables"]
    fn search_is_broad_before_selection_then_ignores_text_and_shows_whole_chain() {
        // No selection: typing 千 searches across species and finds the unrelated 疾光千兽 family too.
        let broad = suggestions("千", &[], &[]);
        for name in ["疾光千兽", "千棘盔", "千棘海针"] {
            assert!(
                broad.iter().any(|x| x == name),
                "broad search should find {name}: {broad:?}"
            );
        }
        for stage in ["海盔虫", "刺盔虫"] {
            assert!(
                broad.iter().any(|x| x == stage),
                "broad hit 千棘盔 also brings its true stage {stage}: {broad:?}"
            );
        }
        // Repro: type 千, choose 千棘盔. The query must be ignored and low stages remain selectable.
        let locked = suggestions("千", &[], &["千棘盔".into()]);
        assert_eq!(locked.first().map(String::as_str), Some("千棘盔"));
        for stage in ["海盔虫", "刺盔虫", "千棘海针"] {
            assert!(
                locked.iter().any(|x| x == stage),
                "selected 千棘盔 must show {stage}: {locked:?}"
            );
        }
        assert!(!locked.iter().any(|x| x == "疾光千兽"));
        // Completely unrelated leftover text still cannot filter the locked chain.
        assert_eq!(
            suggestions("毫不相关的文字", &[], &["千棘盔".into()]),
            locked
        );
        assert_eq!(locked.len(), 4);
        // 小翼龙/翼龙 remain separate and lock to their real two-member family.
        assert_eq!(
            suggestions("翼龙", &[], &["小翼龙".into()]),
            vec!["小翼龙", "翼龙"]
        );
        assert_eq!(
            suggestions("小翼", &[], &["翼龙".into()]),
            vec!["翼龙", "小翼龙"]
        );
        // A species without an evolution family stays alone.
        assert_eq!(
            suggestions("千", &[], &["不存在的精灵".into()]),
            vec!["不存在的精灵"]
        );
    }

    #[test]
    #[ignore = "requires optional local handbook and evolution tables"]
    fn captured_matches_stay_first_and_empty_query_lists_captured_only() {
        let captured = vec!["小翼龙".to_string(), "果冻".to_string()];
        assert_eq!(suggestions("", &captured, &[]), captured);
        let s = suggestions("小翼", &captured, &[]);
        assert_eq!(s.first().map(String::as_str), Some("小翼龙"));
        assert!(s.iter().any(|x| x == "翼龙"));
        // Captured substring hits may lead the broad list before selection...
        let c = vec!["疾光千兽".to_string()];
        assert_eq!(
            suggestions("千", &c, &[]).first().map(String::as_str),
            Some("疾光千兽")
        );
        // ...but after choosing 千棘盔 only its complete family remains, not the captured other family.
        let locked = suggestions("千", &c, &["千棘盔".into()]);
        assert_eq!(locked.len(), 4);
        assert!(!locked.iter().any(|x| x == "疾光千兽"));
    }
}
