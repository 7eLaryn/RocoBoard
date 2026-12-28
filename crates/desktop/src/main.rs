//! One binary, three separate event loops. No executables are extracted at startup.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod windows;

use serde_json::Value;
use std::{
    env,
    fs::{self, TryLockError},
    io,
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode},
    thread,
    time::{Duration, Instant},
};

fn argument<'a>(args: &'a [String], key: &str) -> io::Result<Option<&'a str>> {
    let Some(idx) = args.iter().position(|a| a == key) else {
        return Ok(None);
    };
    let value = args
        .get(idx + 1)
        .filter(|v| !v.is_empty() && !v.starts_with("--"))
        .ok_or_else(|| io::Error::other(format!("缺少 {key} 的参数")))?;
    Ok(Some(value))
}

fn port_number(args: &[String]) -> io::Result<u16> {
    argument(args, "--port")?
        .unwrap_or("8787")
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| io::Error::other("端口号必须为 1 至 65535 的整数"))
}

// Only recognize known local build destinations. A copy in an arbitrary
// subdirectory must not inherit a parent workspace's history.
fn workspace_data_root(dir: &Path) -> Option<PathBuf> {
    let root = if dir.ends_with("rust/dist") {
        dir.ancestors().nth(2)?
    } else if dir.ends_with("维护/运行环境/.toolchain/target/release")
        || dir.ends_with("维护/运行环境/.toolchain/target/debug")
    {
        dir.ancestors().nth(5)?
    } else if dir.ends_with(".toolchain/target/release")
        || dir.ends_with(".toolchain/target/debug")
        || dir.ends_with("rust/target/release")
        || dir.ends_with("rust/target/debug")
    {
        dir.ancestors().nth(3)?
    } else {
        dir
    };
    if !root.join("rust/Cargo.toml").is_file() {
        return None;
    }
    let runtime = root.join("维护/运行环境");
    if runtime.join("3-战斗看板").is_dir() {
        return Some(runtime);
    }
    root.join("3-战斗看板").is_dir().then(|| root.to_path_buf())
}

fn data_root(args: &[String], exe: &Path) -> io::Result<PathBuf> {
    if let Some(path) = argument(args, "--root")? {
        return std::path::absolute(path);
    }
    if let Some(root) = exe.parent().and_then(workspace_data_root) {
        return Ok(root);
    }
    env::var_os("LOCALAPPDATA")
        .filter(|p| !p.is_empty())
        .map(|p| PathBuf::from(p).join("RocoBoard"))
        .ok_or_else(|| io::Error::other("找不到本地应用数据目录，请用 --root 指定目录"))
}

fn server_identity(agent: &ureq::Agent, base: &str) -> Option<u64> {
    let health = agent
        .get(&format!("{base}/api/health"))
        .call()
        .ok()?
        .into_json::<Value>()
        .ok()?;
    health["ok"].as_bool().filter(|ok| *ok)?;
    health["pid"].as_u64()
}

struct Session {
    #[cfg(windows)]
    job: windows::Job,
    exe: PathBuf,
    base: String,
    agent: ureq::Agent,
}

impl Session {
    fn spawn(&self, role: &str, args: &[&str]) -> io::Result<Child> {
        let mut command = Command::new(&self.exe);
        command
            .arg(role)
            .args(args)
            .arg("--root")
            .arg(env::current_dir()?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        #[cfg(windows)]
        if let Err(error) = self.job.track(&child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other(format!(
                "无法管理 {role} 子进程 · {error}"
            )));
        }
        Ok(child)
    }

    fn wait_for_server(&self, server: &mut Child) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Some(status) = server.try_wait()? {
                return Err(io::Error::other(format!("看板服务启动失败 · {status}")));
            }
            if let Some(pid) = server_identity(&self.agent, &self.base) {
                return if pid == u64::from(server.id()) {
                    Ok(())
                } else {
                    Err(io::Error::other(
                        "端口已被其他进程使用，请用 --port 选择其他端口",
                    ))
                };
            }
            thread::sleep(Duration::from_millis(80));
        }
        Err(io::Error::other(
            "等待本地看板服务超时，请检查数据目录和端口",
        ))
    }

    fn shutdown(&self, server: &mut Child) -> io::Result<()> {
        if server.try_wait()?.is_some() {
            return Ok(());
        }
        // The quit control can also be invoked by the dashboard itself. Never
        // try to stop a replacement server, even if it speaks the same API.
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            match server_identity(&self.agent, &self.base) {
                Some(pid) if pid == u64::from(server.id()) => break,
                _ if server.try_wait()?.is_some() => return Ok(()),
                Some(_) => return Err(io::Error::other("端口服务已更换，已跳过退出请求")),
                None if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
                None => return Err(io::Error::other("本地服务没有响应")),
            }
        }
        let token = self
            .agent
            .get(&format!("{}/api/token", self.base))
            .set("X-Board-Client", "native")
            .call()
            .map_err(io::Error::other)?
            .into_json::<Value>()?;
        let token = token["token"]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| io::Error::other("本地服务未返回退出凭据"))?;
        if server.try_wait()?.is_none() {
            let response = self
                .agent
                .post(&format!("{}/api/quit", self.base))
                .set("X-Board-Token", token)
                .timeout(Duration::from_secs(10))
                .send_string("")
                .map_err(io::Error::other)?
                .into_json::<Value>()?;
            if response["ok"] != true {
                return Err(io::Error::other("本地服务未确认保存"));
            }
        }
        Ok(())
    }
}

fn stop_owned(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn launch(exe: PathBuf, port: u16, offline: bool) -> io::Result<()> {
    // A per-data-directory lock covers the whole lifetime, not just startup.
    // Independent data directories may run concurrently on different ports.
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(".runtime/desktop.lock")?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(()),
        Err(TryLockError::Error(error)) => return Err(error),
    }
    let addr = (Ipv4Addr::LOCALHOST, port);
    drop(TcpListener::bind(addr).map_err(|e| {
        io::Error::other(format!(
            "无法使用本机端口 {port}，请用 --port 选择其他端口。\n{e}"
        ))
    })?);
    let session = Session {
        #[cfg(windows)]
        job: windows::Job::new()?,
        exe,
        base: format!("http://127.0.0.1:{port}"),
        agent: ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(Duration::from_millis(200))
            .timeout(Duration::from_secs(2))
            .build(),
    };
    env::set_var("ROCO_BOARD_URL", &session.base);
    let port = port.to_string();
    let mut options = vec!["--port", &port];
    if offline {
        options.push("--offline");
    }
    let mut server = session.spawn("--server", &options)?;
    if let Err(e) = session.wait_for_server(&mut server) {
        stop_owned(&mut server);
        return Err(e);
    }
    let mut overlay = session.spawn("--overlay", &["--url", &session.base]);
    if overlay.is_ok() {
        gpui_dashboard::run();
    }
    if let Ok(child) = &mut overlay {
        stop_owned(child);
    }
    let result = session.shutdown(&mut server);
    let deadline = Instant::now() + Duration::from_secs(2);
    while server.try_wait()?.is_none() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(40));
    }
    stop_owned(&mut server);
    overlay?;
    result.map_err(|e| io::Error::other(format!("未能确认看板历史已保存。\n{e}")))
}

fn run() -> io::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let exe = env::current_exe()?;
    let root = data_root(&args, &exe)?;
    let port = port_number(&args)?;
    fs::create_dir_all(root.join(".runtime"))?;
    if args.iter().any(|a| a == "--server") {
        // A manually supplied relative --root is resolved by battle-server
        // against the caller's directory. The launcher passes an absolute path.
        if !args.iter().any(|a| a == "--root") {
            env::set_current_dir(&root)?;
        }
        battle_server::run();
        return Ok(());
    }
    env::set_current_dir(&root)?;
    if args.iter().any(|a| a == "--overlay") {
        gpui_overlay::run();
        return Ok(());
    }
    if args.iter().any(|a| a == "--url") {
        return Err(io::Error::other("请用 --port 指定本地看板端口"));
    }
    launch(exe, port, args.iter().any(|a| a == "--offline"))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            #[cfg(windows)]
            windows::report(&error.to_string());
            #[cfg(not(windows))]
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_defaults_and_rejects_invalid_values() {
        assert_eq!(port_number(&[]).unwrap(), 8787);
        assert_eq!(
            port_number(&["--port".into(), "28787".into()]).unwrap(),
            28787
        );
        for value in ["", "0", "65536", "--offline"] {
            assert!(port_number(&["--port".into(), value.into()]).is_err());
        }
        assert!(port_number(&["--port".into()]).is_err());
    }

    #[test]
    fn explicit_root_is_absolute_and_takes_precedence() {
        let path = data_root(
            &["--root".into(), "测试数据".into()],
            Path::new("RocoBoard.exe"),
        )
        .unwrap();
        assert!(path.is_absolute());
        assert!(path.ends_with("测试数据"));
    }

    #[test]
    fn local_builds_follow_the_runtime_move_but_copies_stay_independent() {
        let root = env::temp_dir().join(format!("roco-local-layout-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let runtime = root.join("维护/运行环境");
        let dist = root.join("rust/dist");
        fs::create_dir_all(&dist).unwrap();
        fs::create_dir(root.join("3-战斗看板")).unwrap();
        assert_eq!(workspace_data_root(&dist), None);
        fs::write(root.join("rust/Cargo.toml"), "[workspace]").unwrap();
        for relative in [
            "",
            "rust/dist",
            ".toolchain/target/release",
            ".toolchain/target/debug",
        ] {
            assert_eq!(
                workspace_data_root(&root.join(relative)).as_ref(),
                Some(&root)
            );
        }
        fs::create_dir_all(runtime.join("3-战斗看板")).unwrap();
        for relative in [
            "",
            "rust/dist",
            "维护/运行环境/.toolchain/target/release",
            "维护/运行环境/.toolchain/target/debug",
            "rust/target/release",
            "rust/target/debug",
        ] {
            let exe = root.join(relative).join("RocoBoard.exe");
            assert_eq!(data_root(&[], &exe).unwrap(), runtime);
        }
        assert_eq!(workspace_data_root(&root.join("copies/dist")), None);
        assert_eq!(
            workspace_data_root(&root.join("other/.toolchain/target/debug")),
            None
        );
        let override_root = root.join("explicit");
        let args = [
            "--root".into(),
            override_root.to_string_lossy().into_owned(),
        ];
        assert_eq!(
            data_root(&args, &dist.join("RocoBoard.exe")).unwrap(),
            override_root
        );
        fs::remove_dir_all(root).unwrap();
    }
}
