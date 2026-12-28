//! Lock/watch rule model shared by the GPUI dashboard and overlay.
//! Evaluation is centralized here so both clients render identical hit results.
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WatchRule {
    #[serde(default)]
    pub enabled: bool,
    /// Legacy/single primary target species (always kept equal to the first choice when choices exist).
    #[serde(default)]
    pub species: String,
    /// All target species judged together by this group, e.g. multiple forms along an evolution chain.
    #[serde(default)]
    pub species_choices: Vec<String>,
    #[serde(default)]
    pub bonuses: Vec<String>,
    /// Exact nature names, e.g. ["固执"].
    #[serde(default)]
    pub natures: Vec<String>,
    /// Positive-stat constraint alternatives, e.g. ["物攻"] for "任意加物攻".
    #[serde(default)]
    pub nature_up: Vec<String>,
    /// Optional negative-stat constraint alternatives; empty means "减什么不限".
    #[serde(default)]
    pub nature_down: Vec<String>,
    #[serde(default)]
    pub medals: Vec<String>,
    /// Optional early gate: evaluate nature first; if it fails, skip bonuses/medals for this group.
    #[serde(default)]
    pub nature_first: bool,
}

fn clean_list(items: Vec<String>, max: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw in items {
        let name = raw.trim().to_string();
        if name.is_empty() || name.chars().count() > 24 || out.contains(&name) {
            continue;
        }
        out.push(name);
        if out.len() >= max {
            break;
        }
    }
    out
}

impl WatchRule {
    pub fn cleaned(mut self) -> Self {
        self.species = self.species.trim().chars().take(24).collect();
        self.species_choices = clean_list(self.species_choices, 32);
        if self.species_choices.is_empty() && !self.species.is_empty() {
            self.species_choices.push(self.species.clone());
        }
        if let Some(first) = self.species_choices.first() {
            self.species = first.clone();
        }
        self.bonuses = clean_list(self.bonuses, 6);
        self.natures = clean_list(self.natures, 30);
        self.nature_up = clean_list(self.nature_up, 6);
        self.nature_down = clean_list(self.nature_down, 6);
        self.medals = clean_list(self.medals, 12);
        self
    }
    pub fn is_armed(&self) -> bool {
        self.enabled && !self.species.trim().is_empty()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WatchConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub groups: Vec<WatchRule>,
}

impl WatchConfig {
    pub fn cleaned(mut self) -> Self {
        self.groups = self
            .groups
            .into_iter()
            .take(24)
            .map(|g| WatchRule {
                enabled: true,
                ..g.cleaned()
            })
            .filter(|g| !g.species.is_empty())
            .collect();
        self
    }
    pub fn is_armed(&self) -> bool {
        self.enabled && self.groups.iter().any(|g| g.is_armed())
    }
    /// Accept either new `{enabled, groups:[...]}` or legacy single-group rule JSON.
    pub fn from_value(v: Value) -> Result<Self, String> {
        if v.get("groups").is_some() {
            serde_json::from_value::<WatchConfig>(v).map_err(|e| e.to_string())
        } else {
            let r = serde_json::from_value::<WatchRule>(v).map_err(|e| e.to_string())?;
            let enabled = r.enabled;
            let groups = if r.species.trim().is_empty() {
                vec![]
            } else {
                vec![r]
            };
            Ok(WatchConfig { enabled, groups })
        }
    }
}

fn names(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Evaluate one slim battle row against the rule.
/// `tracked=false` means the row species is not the target and should render unchanged.
pub fn evaluate(rule: &WatchRule, row: &Value) -> Value {
    if !rule.is_armed() {
        return json!({"active": false, "tracked": false});
    }
    let species = text(row, "species");
    let species_hint = text(row, "species_hint");
    let targets: Vec<&str> = if rule.species_choices.is_empty() {
        vec![rule.species.trim()]
    } else {
        rule.species_choices
            .iter()
            .map(|x| x.trim())
            .filter(|x| !x.is_empty())
            .collect()
    };
    let species_match = targets
        .iter()
        .any(|target| species == *target || (species.is_empty() && species_hint == *target));
    if !species_match {
        return json!({"active": true, "tracked": false});
    }
    let matched_species = if !species.is_empty() {
        species
    } else {
        species_hint
    };
    let actual_bonus = names(row, "bonus");
    let actual_medals = names(row, "medal_names");
    let actual_nature = text(row, "nature");
    let actual_up = text(row, "nature_up");
    let actual_down = text(row, "nature_down");

    let mut matched_bonus = Vec::new();
    let mut missing = Vec::new();
    let mut bonus_detail = Vec::new();
    for want in &rule.bonuses {
        let hit = actual_bonus.iter().any(|x| x == want);
        if hit {
            matched_bonus.push(want.clone());
        } else {
            missing.push(format!("加成·{}", want));
        }
        bonus_detail.push(json!({"name": want, "matched": hit}));
    }

    let has_stat_constraint = !rule.nature_up.is_empty() || !rule.nature_down.is_empty();
    let nature_required = !rule.natures.is_empty() || has_stat_constraint;
    let name_match = !actual_nature.is_empty() && rule.natures.iter().any(|x| x == actual_nature);
    let match_by_up = !rule.nature_up.is_empty()
        && !actual_up.is_empty()
        && rule.nature_up.iter().any(|x| x == actual_up);
    let match_by_down = !rule.nature_down.is_empty()
        && !actual_down.is_empty()
        && rule.nature_down.iter().any(|x| x == actual_down);
    let up_ok = rule.nature_up.is_empty() || match_by_up;
    let down_ok = rule.nature_down.is_empty() || match_by_down;
    let constraint_match = has_stat_constraint && up_ok && down_ok;
    let nature_matched = nature_required && (name_match || constraint_match);
    if rule.nature_first && nature_required && !nature_matched {
        return json!({
            "active": true, "tracked": false, "gate_failed": true,
            "gate": "nature", "group_species": species,
        });
    }
    if nature_required && !nature_matched {
        let mut alt: Vec<String> = rule.natures.clone();
        if !rule.nature_up.is_empty() || !rule.nature_down.is_empty() {
            let up = if rule.nature_up.is_empty() {
                "任意".to_string()
            } else {
                rule.nature_up.join("/")
            };
            let down = if rule.nature_down.is_empty() {
                "不限".to_string()
            } else {
                rule.nature_down.join("/")
            };
            alt.push(format!("加{}减{}", up, down));
        }
        missing.push(format!("性格·{}", alt.join("/")));
    }

    let mut matched_medals = Vec::new();
    let mut medal_detail = Vec::new();
    for want in &rule.medals {
        let hit = actual_medals.iter().any(|x| x == want);
        if hit {
            matched_medals.push(want.clone());
        } else {
            missing.push(format!("奖牌·{}", want));
        }
        medal_detail.push(json!({"name": want, "matched": hit}));
    }

    let total = 1 + rule.bonuses.len() + usize::from(nature_required) + rule.medals.len();
    let matched = 1 + matched_bonus.len() + usize::from(nature_matched) + matched_medals.len();
    let full = matched >= total;
    // Compact human label based on desired nature; with no explicit nature, use the plus-stat constraint(s).
    let nature_label = if !rule.natures.is_empty() {
        rule.natures.join("/")
    } else if !rule.nature_up.is_empty() {
        rule.nature_up.join("/")
    } else if !rule.nature_down.is_empty() {
        format!("{}↓", rule.nature_down.join("/"))
    } else {
        String::new()
    };
    // For a multi-species evolution group the badge names the actual encountered species.
    let hit_label = format!("{}{}", nature_label, matched_species);
    let nature_total = usize::from(nature_required);
    let nature_matched_count = usize::from(nature_matched);
    let bonus_matched_count = matched_bonus.len();
    let bonus_total = rule.bonuses.len();
    let medal_matched_count = matched_medals.len();
    let medal_total = rule.medals.len();
    let mut eval = Map::new();
    eval.insert("active".into(), json!(true));
    eval.insert("tracked".into(), json!(true));
    eval.insert("hit_label".into(), json!(hit_label));
    eval.insert("nature_matched_count".into(), json!(nature_matched_count));
    eval.insert("nature_total".into(), json!(nature_total));
    eval.insert("bonus_matched_count".into(), json!(bonus_matched_count));
    eval.insert("bonus_total".into(), json!(bonus_total));
    eval.insert("medal_matched_count".into(), json!(medal_matched_count));
    eval.insert("medal_total".into(), json!(medal_total));
    eval.insert("full".into(), json!(full));
    eval.insert("matched".into(), json!(matched));
    eval.insert("total".into(), json!(total));
    eval.insert("remaining".into(), json!(total.saturating_sub(matched)));
    eval.insert("missing".into(), json!(missing));
    eval.insert("matched_bonus".into(), json!(matched_bonus));
    eval.insert("bonuses".into(), json!(bonus_detail));
    eval.insert("matched_medals".into(), json!(matched_medals));
    eval.insert("medals".into(), json!(medal_detail));
    eval.insert(
        "nature".into(),
        json!({
            "required": nature_required,
            "matched": nature_matched,
            "match_by_name": name_match,
            "match_by_up": match_by_up,
            "match_by_down": match_by_down,
            "actual_name": actual_nature,
            "actual_up": actual_up,
            "actual_down": actual_down,
        }),
    );
    Value::Object(eval)
}

/// Evaluate all groups (OR across groups, each group AND across its own terms).
/// The flattened result is the best matching group (any full hit first, otherwise highest progress),
/// with `group_no` (1-based) and per-group details in `groups`.
pub fn evaluate_config(config: &WatchConfig, row: &Value) -> Value {
    if !config.is_armed() {
        return json!({"active": false, "tracked": false});
    }
    let mut best: Option<Value> = None;
    let mut details: Vec<Value> = Vec::new();
    for (idx, group) in config.groups.iter().enumerate() {
        let mut e = evaluate(group, row);
        if e.get("tracked").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        e["group_index"] = json!(idx);
        e["group_no"] = json!(idx + 1);
        let e_full = e.get("full").and_then(Value::as_bool).unwrap_or(false);
        let e_matched = e.get("matched").and_then(Value::as_i64).unwrap_or(0);
        let e_remaining = e
            .get("remaining")
            .and_then(Value::as_i64)
            .unwrap_or(i64::MAX);
        details.push(e.clone());
        let better = match &best {
            None => true,
            Some(b) => {
                let b_full = b.get("full").and_then(Value::as_bool).unwrap_or(false);
                let b_matched = b.get("matched").and_then(Value::as_i64).unwrap_or(0);
                let b_remaining = b
                    .get("remaining")
                    .and_then(Value::as_i64)
                    .unwrap_or(i64::MAX);
                match (e_full, b_full) {
                    (true, false) => true,
                    (false, true) => false,
                    _ => (e_matched, -e_remaining) > (b_matched, -b_remaining),
                }
            }
        };
        if better {
            best = Some(e);
        }
    }
    match best {
        None => json!({"active": true, "tracked": false}),
        Some(mut b) => {
            b["groups"] = json!(details);
            b
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> WatchRule {
        WatchRule {
            enabled: true,
            species: "恶魔狼".into(),
            species_choices: vec![],
            bonuses: vec!["物攻".into(), "生命".into(), "速度".into()],
            natures: vec!["固执".into()],
            nature_up: vec!["物攻".into()],
            nature_down: vec![],
            medals: vec!["大块头".into(), "婉转声".into()],
            nature_first: false,
        }
    }
    fn row(species: &str, nature: &str, up: &str, bonus: &[&str], medals: &[&str]) -> Value {
        json!({"species": species, "nature": nature, "nature_up": up, "bonus": bonus, "medal_names": medals})
    }

    #[test]
    fn preserves_all_thirty_nature_choices() {
        let natures = (1..=30).map(|i| format!("性格{i}")).collect::<Vec<_>>();
        let parsed = WatchConfig::from_value(
            json!({"enabled": true, "groups":[{"species":"恶魔狼","natures": natures}]}),
        )
        .unwrap()
        .cleaned();
        assert_eq!(parsed.groups[0].natures, natures);
    }

    #[test]
    fn full_hit_requires_all_selected_terms() {
        let r = row(
            "恶魔狼",
            "固执",
            "物攻",
            &["物攻", "生命", "速度", "魔攻"],
            &["大块头", "婉转声", "轻风之息"],
        );
        let e = evaluate(&rule(), &r);
        assert_eq!(e["tracked"], true);
        assert_eq!(e["full"], true);
        assert_eq!(e["matched"], 7);
        assert_eq!(e["total"], 7);
        assert_eq!(e["remaining"], 0);
        assert_eq!(e["nature"]["match_by_name"], true);
        assert_eq!(e["nature"]["match_by_up"], true);
        assert_eq!(e["matched_bonus"], json!(["物攻", "生命", "速度"]));
        assert_eq!(e["matched_medals"], json!(["大块头", "婉转声"]));
        assert_eq!(e["missing"], json!([]));
    }

    #[test]
    fn partial_hit_reports_matches_and_missing_terms() {
        let r = row(
            "恶魔狼",
            "固执",
            "物攻",
            &["物攻", "生命", "魔攻"],
            &["大块头", "粗嗓门"],
        );
        let e = evaluate(&rule(), &r);
        assert_eq!(e["full"], false);
        assert_eq!(e["matched"], 5);
        assert_eq!(e["total"], 7);
        assert_eq!(e["remaining"], 2);
        assert_eq!(e["matched_bonus"], json!(["物攻", "生命"]));
        assert_eq!(e["matched_medals"], json!(["大块头"]));
        assert_eq!(e["missing"], json!(["加成·速度", "奖牌·婉转声"]));
        assert_eq!(e["bonuses"][2]["matched"], false);
        assert_eq!(e["medals"][1]["matched"], false);
    }

    #[test]
    fn nature_alternatives_are_or_and_species_is_a_gate() {
        let mut other_name = row("恶魔狼", "大胆", "物攻", &["物攻"], &[]);
        let e = evaluate(&rule(), &other_name);
        assert_eq!(e["nature"]["matched"], true);
        assert_eq!(e["nature"]["match_by_name"], false);
        assert_eq!(e["nature"]["match_by_up"], true);
        other_name["nature"] = json!("开朗");
        other_name["nature_up"] = json!("速度");
        let e = evaluate(&rule(), &other_name);
        assert_eq!(e["nature"]["matched"], false);
        assert!(e["missing"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().starts_with("性格·")));
        let mut name_only = rule();
        name_only.nature_up.clear();
        let r = row("恶魔狼", "固执", "物防", &[], &[]);
        assert_eq!(evaluate(&name_only, &r)["nature"]["matched"], true);
        let unrelated = row(
            "伊雷龙",
            "固执",
            "物攻",
            &["物攻", "生命", "速度"],
            &["大块头", "婉转声"],
        );
        assert_eq!(evaluate(&rule(), &unrelated)["tracked"], false);
    }

    #[test]
    fn multiple_exact_natures_and_optional_down_constraint() {
        let mut exact = rule();
        exact.natures = vec!["固执".into(), "调皮".into(), "勇敢".into()];
        exact.nature_up.clear();
        exact.nature_down.clear();
        for n in ["固执", "调皮", "勇敢"] {
            let r = row("恶魔狼", n, "物攻", &[], &[]);
            assert_eq!(evaluate(&exact, &r)["nature"]["matched"], true, "{}", n);
        }
        let r = row("恶魔狼", "大胆", "物攻", &[], &[]);
        assert_eq!(evaluate(&exact, &r)["nature"]["matched"], false);

        let mut down = WatchRule {
            enabled: true,
            species: "恶魔狼".into(),
            ..Default::default()
        };
        down.nature_up = vec!["物攻".into()];
        down.nature_down = vec!["速度".into()];
        let mut r = row("恶魔狼", "勇敢", "物攻", &[], &[]);
        r["nature_down"] = json!("速度");
        assert_eq!(evaluate(&down, &r)["nature"]["matched"], true);
        r["nature_down"] = json!("物防");
        assert_eq!(evaluate(&down, &r)["nature"]["matched"], false);
        down.nature_down.clear();
        assert_eq!(evaluate(&down, &r)["nature"]["matched"], true);
    }

    #[test]
    fn nature_first_gate_skips_group_without_touching_bonuses() {
        let mut gated = WatchRule {
            enabled: true,
            species: "小翼龙".into(),
            bonuses: vec!["物攻".into(), "速度".into(), "生命".into()],
            nature_up: vec!["物攻".into()],
            nature_first: true,
            ..Default::default()
        };
        // Wrong nature: bonuses all present, yet the group is skipped entirely (no partial highlight).
        let r_bad = row("小翼龙", "胆小", "速度", &["物攻", "速度", "生命"], &[]);
        let e = evaluate(&gated, &r_bad);
        assert_eq!(e["tracked"], false);
        assert_eq!(e["gate_failed"], true);
        assert!(e.get("matched_bonus").is_none());
        let cfg = WatchConfig {
            enabled: true,
            groups: vec![gated.clone()],
        };
        assert_eq!(evaluate_config(&cfg, &r_bad)["tracked"], false);
        // Matching nature passes the gate, then bonuses determine full/partial as usual.
        let r_ok = row("小翼龙", "大胆", "物攻", &["物攻", "速度", "生命"], &[]);
        let e = evaluate(&gated, &r_ok);
        assert_eq!(e["full"], true);
        assert_eq!(e["matched"], 5);
        // Without nature_first the same wrong-nature pet is still partial (bonuses can match).
        gated.nature_first = false;
        let e = evaluate(&gated, &r_bad);
        assert_eq!(e["tracked"], true);
        assert_eq!(e["matched"], 4);
        // A second non-gated group can still match when the first group is gated out.
        let mut g2 = WatchRule {
            enabled: true,
            species: "小翼龙".into(),
            bonuses: vec!["物攻".into(), "速度".into(), "生命".into()],
            ..Default::default()
        };
        g2.nature_first = true;
        gated.nature_first = true;
        let cfg = WatchConfig {
            enabled: true,
            groups: vec![gated, g2],
        };
        let e = evaluate_config(&cfg, &r_bad);
        assert_eq!(e["tracked"], true);
        assert_eq!(e["full"], true);
        assert_eq!(e["group_no"], 2);
    }

    #[test]
    fn disabled_or_empty_species_is_inactive_and_lists_are_cleaned() {
        let r = row("恶魔狼", "固执", "物攻", &[], &[]);
        let mut off = rule();
        off.enabled = false;
        assert_eq!(evaluate(&off, &r)["active"], false);
        let empty = WatchRule {
            enabled: true,
            species: "  ".into(),
            ..Default::default()
        };
        assert_eq!(evaluate(&empty, &r)["active"], false);
        let cleaned = WatchRule {
            enabled: true,
            species: " 恶魔狼 ".into(),
            species_choices: vec![" 翼龙 ".into(), "小翼龙".into(), "翼龙".into(), "".into()],
            bonuses: vec![" 物攻 ".into(), "物攻".into(), "".into(), "生命".into()],
            natures: vec![" 固执 ".into(), "固执".into()],
            nature_up: vec!["物攻".into()],
            nature_down: vec![" 速度 ".into(), "速度".into(), "魔攻".into()],
            medals: vec!["大块头".into()],
            nature_first: false,
        }
        .cleaned();
        assert_eq!(cleaned.nature_down, vec!["速度", "魔攻"]);
        assert_eq!(cleaned.species, "翼龙");
        assert_eq!(cleaned.species_choices, vec!["翼龙", "小翼龙"]);
        assert_eq!(cleaned.bonuses, vec!["物攻", "生命"]);
        assert_eq!(cleaned.natures, vec!["固执"]);
    }

    #[test]
    fn grouped_rules_or_match_and_report_best_group() {
        let g1 = WatchRule {
            enabled: true,
            species: "小翼龙".into(),
            bonuses: vec!["物攻".into(), "速度".into(), "生命".into()],
            nature_up: vec!["物攻".into()],
            ..Default::default()
        };
        let g2 = WatchRule {
            enabled: true,
            species: "小翼龙".into(),
            bonuses: vec!["生命".into(), "物攻".into(), "物防".into()],
            natures: vec!["平和".into()],
            ..Default::default()
        };
        let g3 = WatchRule {
            enabled: true,
            species: "恶魔狼".into(),
            bonuses: vec!["生命".into(), "速度".into()],
            nature_down: vec!["魔攻".into()],
            ..Default::default()
        };
        let cfg = WatchConfig {
            enabled: true,
            groups: vec![g1, g2, g3],
        }
        .cleaned();
        assert_eq!(cfg.groups.len(), 3);

        let mut r1 = row("小翼龙", "固执", "物攻", &["物攻", "速度", "生命"], &[]);
        r1["nature_down"] = json!("魔攻");
        let e = evaluate_config(&cfg, &r1);
        assert_eq!(e["full"], true);
        assert_eq!(e["group_no"], 1);
        assert_eq!(e["matched"], 5);
        assert_eq!(e["hit_label"], "物攻小翼龙");
        assert_eq!(e["nature_matched_count"], 1);
        assert_eq!(e["nature_total"], 1);
        assert_eq!(e["bonus_matched_count"], 3);
        assert_eq!(e["bonus_total"], 3);
        // Both 小翼龙 groups are evaluated; group 2 is partial (missing 物防 / 平和).
        assert_eq!(e["groups"].as_array().unwrap().len(), 2);

        let mut r2 = row("小翼龙", "平和", "生命", &["生命", "物攻", "物防"], &[]);
        r2["nature_down"] = json!("魔攻");
        let e = evaluate_config(&cfg, &r2);
        assert_eq!(e["full"], true);
        assert_eq!(e["group_no"], 2);
        assert_eq!(e["hit_label"], "平和小翼龙");
        assert_eq!(e["groups"].as_array().unwrap().len(), 2);

        let mut r3 = row("恶魔狼", "开朗", "速度", &["生命", "速度"], &[]);
        r3["nature_down"] = json!("魔攻");
        let e = evaluate_config(&cfg, &r3);
        assert_eq!(e["full"], true);
        assert_eq!(e["group_no"], 3);
        assert_eq!(e["hit_label"], "魔攻↓恶魔狼");
        assert_eq!(e["bonus_matched_count"], 2);
        assert_eq!(e["bonus_total"], 2);
        assert_eq!(e["nature"]["match_by_down"], true);
        assert_eq!(e["nature"]["match_by_up"], false);
        assert_eq!(e["groups"].as_array().unwrap().len(), 1);

        let mut rp = row("小翼龙", "大胆", "物攻", &["物攻", "生命", "魔攻"], &[]);
        rp["nature_down"] = json!("物防");
        let e = evaluate_config(&cfg, &rp);
        assert_eq!(e["full"], false);
        assert_eq!(e["group_no"], 1);
        assert_eq!(e["matched"], 4);
        assert_eq!(e["total"], 5);
        assert_eq!(e["groups"].as_array().unwrap().len(), 2);

        let unrelated = row("伊雷龙", "开朗", "速度", &["生命", "速度"], &[]);
        assert_eq!(evaluate_config(&cfg, &unrelated)["tracked"], false);
        let mut off = cfg.clone();
        off.enabled = false;
        assert_eq!(evaluate_config(&off, &rp)["active"], false);

        let legacy = WatchConfig::from_value(json!({
            "enabled": true, "species": "恶魔狼", "bonuses": ["物攻"],
            "natures": ["固执"], "nature_up": [], "nature_down": [], "medals": []
        }))
        .unwrap();
        assert_eq!(legacy.groups.len(), 1);
        assert_eq!(legacy.groups[0].species, "恶魔狼");
    }

    #[test]
    fn one_group_treats_multiple_evolution_chain_species_as_alternatives_with_shared_conditions() {
        let cfg = WatchConfig::from_value(json!({
            "enabled": true,
            "groups": [{
                "species": "小翼龙",
                "species_choices": ["小翼龙", "翼龙"],
                "bonuses": ["物攻", "速度"],
                "natures": [],
                "nature_up": ["物攻"],
                "nature_down": [],
                "medals": [],
                "nature_first": true
            }]
        }))
        .unwrap()
        .cleaned();
        assert_eq!(cfg.groups[0].species_choices, vec!["小翼龙", "翼龙"]);
        let baby = row("小翼龙", "固执", "物攻", &["物攻", "速度"], &[]);
        let evolved = row("翼龙", "固执", "物攻", &["物攻", "速度"], &[]);
        let unrelated = row("恶魔狼", "固执", "物攻", &["物攻", "速度"], &[]);
        let eb = evaluate_config(&cfg, &baby);
        let ee = evaluate_config(&cfg, &evolved);
        assert_eq!(eb["full"], true);
        assert_eq!(ee["full"], true);
        assert_eq!(eb["group_no"], 1);
        assert_eq!(ee["group_no"], 1);
        assert_eq!(eb["hit_label"], "物攻小翼龙");
        assert_eq!(
            ee["hit_label"], "物攻翼龙",
            "label uses actual encountered evolution"
        );
        assert_eq!(evaluate_config(&cfg, &unrelated)["tracked"], false);
        // Legacy single species remains a one-element choice list after cleaning.
        let legacy = WatchRule {
            enabled: true,
            species: "恶魔狼".into(),
            ..WatchRule::default()
        }
        .cleaned();
        assert_eq!(legacy.species_choices, vec!["恶魔狼"]);
    }
}
