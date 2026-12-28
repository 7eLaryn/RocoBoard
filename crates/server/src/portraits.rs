//! Resolve form-specific avatars once at startup. The image key and the
//! form ID are distinct, even when files for both happen to exist.
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

#[derive(Clone, Default)]
pub(super) struct Portraits {
    pub images: Value,
    available: HashSet<String>,
}

impl Portraits {
    pub fn load(root: &Path, cfg: &Path) -> Self {
        let images = std::fs::read(cfg.join("images.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let mut available = HashSet::new();
        for base in ["resources/icons/HeadIcon", "3-战斗看板/icons/HeadIcon"] {
            for entry in std::fs::read_dir(root.join(base))
                .into_iter()
                .flatten()
                .flatten()
            {
                let path = entry.path();
                if path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("webp"))
                    && entry.file_type().is_ok_and(|ty| ty.is_file())
                {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        available.insert(stem.to_owned());
                    }
                }
            }
        }
        Self { images, available }
    }

    fn mapped<'a>(&'a self, entry: &'a Value, keys: [&str; 2]) -> Option<&'a str> {
        keys.into_iter().find_map(|k| {
            let stem = entry[k].as_str()?.trim();
            self.available.get(stem).map(String::as_str)
        })
    }

    /// Preserve the original avatar, even on a confirmed mutation. The
    /// handbook's ordinary alias is a fallback for a missing file only.
    pub fn resolve(&self, id: i64) -> String {
        if id == 9006 {
            return "icons/static/img_longqizi_png.webp".into();
        }
        let id = id.to_string();
        let key = if self.available.contains(&id) {
            &id
        } else {
            self.mapped(&self.images[&id], ["h", "b"]).unwrap_or(&id)
        };
        format!("icons/HeadIcon/{key}.webp")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TestRoot;
    use crate::{config_dir, icon_file, slim_battle, Tables};
    use serde_json::json;

    #[test]
    fn existing_avatar_stays_identical_for_predictions_and_confirmations() {
        let root = TestRoot::create();
        root.write(
            "resources/tables/images.json",
            r#"{"5016":{"h":"missing","b":"4011","sh":"missing_1","sb":"4011_1"},"5017":{"b":"4011"}}"#,
        );
        root.write("resources/icons/HeadIcon/5016.webp", "direct");
        root.write("3-战斗看板/icons/HeadIcon/4011.webp", "alias");
        root.write("resources/icons/HeadIcon/4011_1.webp", "variant");
        let portraits = Portraits::load(&root.0, &config_dir(&root.0));
        let tables = Tables {
            portraits,
            ..Tables::default()
        };
        let mut row =
            json!({"units":[{"raw":{"base_conf_id":5016}}],"mutation_pred":{"shiny":true}});
        assert_eq!(
            slim_battle(&row, &tables)["head_icon"],
            "icons/HeadIcon/5016.webp"
        );
        row["shield_break"] = json!({"shiny":true,"colorful":true});
        assert_eq!(
            slim_battle(&row, &tables)["head_icon"],
            "icons/HeadIcon/5016.webp"
        );
        assert_eq!(
            tables.portraits.resolve(9006),
            "icons/static/img_longqizi_png.webp"
        );
        assert_eq!(tables.portraits.resolve(5005), "icons/HeadIcon/5005.webp");
        assert_eq!(tables.portraits.resolve(5017), "icons/HeadIcon/4011.webp");
    }

    #[test]
    #[ignore = "requires optional local handbook, tables and icons"]
    fn local_handbook_portrait_coverage() {
        use std::collections::BTreeSet;
        let root = std::env::var_os("ROCO_TEST_ROOT")
            .filter(|root| !root.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
                if project.join("resources/tables").is_dir() {
                    project
                } else if project.join("../维护/运行环境/3-战斗看板").is_dir() {
                    project.join("../维护/运行环境")
                } else {
                    project.join("..")
                }
            });
        let catalog: Value = serde_json::from_slice(
            &std::fs::read(toolbox_client::compat::handbook_path(&root, false)).unwrap(),
        )
        .unwrap();
        let portraits = Portraits::load(&root, &config_dir(&root));
        let entries = catalog["handbook"].as_array().unwrap();
        let mut forms = BTreeSet::new();
        let mut aliases = BTreeSet::new();
        for entry in entries {
            for form in entry["forms"].as_array().unwrap() {
                forms.insert(form["petbaseId"].as_i64().unwrap());
            }
            for id in entry["petbaseIds"].as_array().unwrap() {
                aliases.insert(id.as_i64().unwrap());
            }
        }
        aliases.retain(|id| !forms.contains(id));
        println!(
            "entries={} forms={} alias_ids={}",
            entries.len(),
            forms.len(),
            aliases.len()
        );
        let exists = |rel: &str| icon_file(&root, rel.strip_prefix("icons/").unwrap()).is_some();
        for (name, set) in [("forms", &forms), ("aliases", &aliases)] {
            let mut missing = Vec::new();
            let (mut direct, mut remapped) = (0, 0);
            for &id in set {
                let old = format!("icons/HeadIcon/{id}.webp");
                let normal = portraits.resolve(id);
                if exists(&old) {
                    assert_eq!(old, normal);
                }
                direct += usize::from(exists(&old));
                remapped += usize::from(normal != old);
                if !exists(&normal) {
                    missing.push(id);
                }
            }
            println!(
                "{name}: direct={direct}, remapped={remapped}, resolved={}, missing={missing:?}",
                set.len() - missing.len()
            );
            if name == "forms" {
                assert!(missing.is_empty());
            }
        }
    }
}
