//! Exercise a real, isolated server. An ephemeral port, a new empty directory
//! and --offline ensure this never touches the user's board, game or toolbox.
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Fixture {
    root: PathBuf,
    child: Option<Child>,
}

impl Fixture {
    fn new() -> Self {
        let mut id = [0; 16];
        getrandom::fill(&mut id).unwrap();
        let root =
            std::env::temp_dir().join(format!("board 单机测试 {:x}", u128::from_le_bytes(id)));
        fs::create_dir(&root).unwrap();
        Self { root, child: None }
    }

    fn start(&mut self) -> String {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_battle-server"));
        cmd.args(["--server", "--port", "0", "--offline", "--root"])
            .arg(&self.root)
            .stdout(Stdio::piped())
            .current_dir(&self.root);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let child = self.child.insert(cmd.spawn().unwrap());
        let mut startup = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut startup)
            .unwrap();
        let port: u16 = startup
            .split_whitespace()
            .find_map(|s| s.strip_prefix("port="))
            .unwrap()
            .parse()
            .unwrap();
        assert_ne!(port, 0);
        format!("http://127.0.0.1:{port}")
    }

    fn stop(&mut self, agent: &ureq::Agent, base: &str, token: &str) {
        let child = self.child.as_mut().unwrap();
        agent
            .post(&format!("{base}/api/quit"))
            .set("X-Board-Token", token)
            .send_string("")
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                assert!(status.success());
                break;
            }
            assert!(Instant::now() < deadline, "server failed to exit");
            std::thread::sleep(Duration::from_millis(30));
        }
        self.child = None;
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn native_api_starts_persists_and_stops_with_no_private_assets() {
    let mut fixture = Fixture::new();
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(8))
        .build();
    let base = fixture.start();
    let get = |path: &str| agent.get(&format!("{base}/api/{path}"));
    let health = get("health").call().unwrap().into_json::<Value>().unwrap();
    assert_eq!(health["pid"], fixture.child.as_ref().unwrap().id());
    assert_eq!(health["connect_attempts"], 0);
    assert_eq!(health["persistence"], true);
    assert!(matches!(
        get("token").call(),
        Err(ureq::Error::Status(403, _))
    ));
    assert!(matches!(
        get("token")
            .set("X-Board-Client", "native")
            .set("Origin", "null")
            .call(),
        Err(ureq::Error::Status(403, _))
    ));
    assert!(matches!(
        agent.post(&format!("{base}/api/quit")).send_string(""),
        Err(ureq::Error::Status(403, _))
    ));
    let native_token = |base: &str| {
        let response = agent
            .get(&format!("{base}/api/token"))
            .set("X-Board-Client", "native")
            .call()
            .unwrap();
        assert_eq!(response.header("Cache-Control"), Some("no-store"));
        response.into_json::<Value>().unwrap()["token"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let token = native_token(&base);
    for _ in 0..3 {
        for path in ["meta", "overlay-state"] {
            let data = get(path).call().unwrap().into_json::<Value>().unwrap();
            assert_eq!(data["overlay_enabled"], true);
        }
    }
    let health = get("health").call().unwrap().into_json::<Value>().unwrap();
    for key in ["meta", "overlay"] {
        assert_eq!(health["poll_cache"][key], json!({"hits":2,"misses":1}));
    }
    agent
        .post(&format!("{base}/api/settings"))
        .set("X-Board-Token", &token)
        .send_json(json!({"overlay_enabled":false}))
        .unwrap();
    for path in ["meta", "overlay-state"] {
        assert_eq!(
            get(path).call().unwrap().into_json::<Value>().unwrap()["overlay_enabled"],
            false
        );
    }
    fixture.stop(&agent, &base, &token);
    assert!(fixture.root.join(".runtime/settings.json").is_file());
    assert!(fixture.root.join(".runtime/rust-shadow.sqlite3").is_file());
    assert!(!fixture.root.join("3-战斗看板").exists());
    let base = fixture.start();
    let new_token = native_token(&base);
    assert_ne!(token, new_token);
    let settings = agent
        .get(&format!("{base}/api/settings"))
        .call()
        .unwrap()
        .into_json::<Value>()
        .unwrap();
    assert_eq!(settings["overlay_enabled"], false);
    fixture.stop(&agent, &base, &new_token);
}
