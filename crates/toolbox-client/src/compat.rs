//! The application and the upgrade checker consume the same reviewed baseline.
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static BASELINE: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../compat/toolbox.json"))
        .expect("invalid compat/toolbox.json")
});

pub fn baseline_version() -> &'static str {
    BASELINE["version"].as_str().expect("missing version")
}

/// Prefer the user's extracted tables. The legacy snapshots remain version-specific.
pub fn handbook_path(root: &Path, seasons: bool) -> PathBuf {
    let file = if seasons {
        "api_handbook-seasons.json"
    } else {
        "api_handbook.json"
    };
    let native = root.join("resources/tables").join(file);
    let legacy = root
        .join("4-协议分析/提取记录")
        .join(format!("v{}_api", baseline_version().replace('.', "")))
        .join(file);
    if native.is_file() || !legacy.is_file() {
        native
    } else {
        legacy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_baseline_is_valid_and_has_catalog_checks() {
        let parts = baseline_version().split('.').collect::<Vec<_>>();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|s| s.parse::<u32>().is_ok()));
        for name in ["entries", "forms", "natures", "medals", "types", "bloods"] {
            assert!(BASELINE["counts"][name].as_u64().unwrap() > 0);
            let digest = BASELINE["sha256"][name].as_str().unwrap();
            assert_eq!(digest.len(), 64);
            assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }

    #[test]
    fn private_snapshots_follow_the_reviewed_version_and_native_tables_win() {
        let root = std::env::temp_dir().join(format!("rocoboard-compat-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let legacy = root
            .join("4-协议分析/提取记录")
            .join(format!("v{}_api", baseline_version().replace('.', "")));
        let native = root.join("resources/tables");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&native).unwrap();
        for (seasons, file) in [
            (false, "api_handbook.json"),
            (true, "api_handbook-seasons.json"),
        ] {
            std::fs::write(legacy.join(file), "{}").unwrap();
            assert_eq!(handbook_path(&root, seasons), legacy.join(file));
            std::fs::write(native.join(file), "{}").unwrap();
            assert_eq!(handbook_path(&root, seasons), native.join(file));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
