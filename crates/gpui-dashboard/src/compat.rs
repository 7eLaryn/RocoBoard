//! Local executable naming is only a hint, never proof of the connected server version.
use std::path::{Path, PathBuf};
pub use toolbox_client::compat::baseline_version;
#[derive(PartialEq, Eq, Default)]
pub struct Status {
    pub candidate: Option<String>,
    pub review: bool,
}

fn version(name: &str) -> Option<[u32; 3]> {
    let s = name
        .strip_prefix("洛克工具箱_v")?
        .strip_suffix("_Windows.exe")?;
    let mut it = s.split('.');
    let parts = [
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    ];
    it.next().is_none().then_some(parts)
}
impl Status {
    pub fn scan() -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let exe = std::env::current_exe().ok();
        Self::scan_from(&cwd, exe.as_deref().and_then(Path::parent))
    }
    fn scan_from(cwd: &Path, exe_dir: Option<&Path>) -> Self {
        let workspace = cwd.ancestors().nth(2).filter(|root| {
            cwd.ends_with("维护/运行环境")
                && cwd.join("3-战斗看板").is_dir()
                && root.join("rust/Cargo.toml").is_file()
        });
        let mut folders = Vec::new();
        if let Some(root) = workspace {
            folders.push(root.join("洛克工具箱"));
            folders.push(root.to_path_buf());
        }
        folders.push(cwd.join("洛克工具箱"));
        folders.push(cwd.to_path_buf());
        if let Some(dir) = exe_dir {
            folders.push(dir.to_path_buf());
        }
        Self::scan_folders(&folders)
    }
    fn scan_folders(folders: &[PathBuf]) -> Self {
        for dir in folders {
            let mut candidates = vec![];
            for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                if let Some(v) = version(&f.file_name().to_string_lossy()) {
                    if f.file_type().is_ok_and(|t| t.is_file()) {
                        candidates.push(v);
                    }
                }
            }
            if !candidates.is_empty() {
                return Self::from_candidates(candidates);
            }
        }
        Self::default()
    }
    fn from_candidates(versions: Vec<[u32; 3]>) -> Self {
        let candidate = versions
            .into_iter()
            .max()
            .map(|[a, b, c]| format!("{a}.{b}.{c}"));
        Self {
            review: candidate
                .as_deref()
                .is_some_and(|x| x != baseline_version()),
            candidate,
        }
    }
    pub fn note(&self) -> String {
        let baseline = baseline_version();
        match &self.candidate {
            Some(v) => format!("本地工具箱文件 {v}   ·   适配基线 {baseline}"),
            None => format!("工具箱适配基线 {baseline}   ·   未找到带版本号的本地文件"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn runtime_uses_workspace_toolbox_only_for_a_recognized_layout() {
        let root = std::env::temp_dir().join(format!("roco-runtime-layout-{}", std::process::id()));
        let runtime = root.join("维护/运行环境");
        let nested = root.join("洛克工具箱");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir_all(runtime.join("3-战斗看板")).unwrap();
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("洛克工具箱_v3.10.0_Windows.exe"), []).unwrap();
        std::fs::write(root.join("洛克工具箱_v9.0.0_Windows.exe"), []).unwrap();
        assert_eq!(Status::scan_from(&runtime, None).candidate, None);
        std::fs::create_dir(root.join("rust")).unwrap();
        std::fs::write(root.join("rust/Cargo.toml"), "[workspace]").unwrap();
        std::fs::write(runtime.join("洛克工具箱_v8.0.0_Windows.exe"), []).unwrap();
        assert_eq!(
            Status::scan_from(&runtime, None).candidate.as_deref(),
            Some("3.10.0")
        );
        let other = root.join("unrelated/运行环境");
        std::fs::create_dir_all(other.join("3-战斗看板")).unwrap();
        assert_eq!(Status::scan_from(&other, None).candidate, None);
        assert_eq!(
            Status::scan_from(&other, Some(&runtime))
                .candidate
                .as_deref(),
            Some("8.0.0")
        );
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn dedicated_toolbox_folder_takes_priority_over_old_root_files() {
        let root = std::env::temp_dir().join(format!("roco-toolbox-folder-{}", std::process::id()));
        let nested = root.join("洛克工具箱");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&nested).unwrap();
        let folders = [nested.clone(), root.clone()];
        std::fs::write(root.join("洛克工具箱_v9.0.0_Windows.exe"), []).unwrap();
        assert_eq!(
            Status::scan_folders(&folders).candidate.as_deref(),
            Some("9.0.0")
        );
        std::fs::write(nested.join("洛克工具箱_v3.9.0_Windows.exe"), []).unwrap();
        std::fs::write(nested.join("洛克工具箱_v3.10.0_Windows.exe"), []).unwrap();
        assert_eq!(
            Status::scan_folders(&folders).candidate.as_deref(),
            Some("3.10.0")
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn newest_candidate_is_numeric_and_does_not_imply_connection() {
        let values = [
            "洛克工具箱_v3.10.0_Windows.exe",
            "洛克工具箱_v3.9.1_Windows.exe",
            "洛克工具箱_v3.1.4_Windows.exe",
            "洛克工具箱_v3.1.4_Windows.exe.bak",
            "other.exe",
        ];
        let s = Status::from_candidates(values.into_iter().filter_map(version).collect());
        assert_eq!(s.candidate.as_deref(), Some("3.10.0"));
        assert_eq!(s.review, baseline_version() != "3.10.0");
        assert!(!Status::default().review);
        let current = version(&format!("洛克工具箱_v{}_Windows.exe", baseline_version())).unwrap();
        assert!(!Status::from_candidates(vec![current]).review);
    }
}
