//! End-to-end tests that drive the compiled `ricegrep` binary.
//!
//! Every child process gets a throwaway HOME and runs inside a temp project,
//! so nothing outside the temp dirs is read or written.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

struct Sandbox {
    home: TempDir,
    project: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        let project = tempfile::Builder::new().prefix("rgproj").tempdir().unwrap();
        std::fs::create_dir(project.path().join("src")).unwrap();
        std::fs::write(
            project.path().join("src/lib.rs"),
            "pub fn parse_widget() {}\npub fn render_gadget() {}\n",
        )
        .unwrap();
        std::fs::write(project.path().join("notes.txt"), "widget notes\n").unwrap();
        Self {
            home: tempfile::tempdir().unwrap(),
            project,
        }
    }

    fn root(&self) -> &Path {
        self.project.path()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ricegrep"));
        cmd.args(args)
            .current_dir(self.root())
            .env("HOME", self.home.path())
            .env("XDG_CONFIG_HOME", self.home.path())
            .env_remove("RICEGREP_GATEWAY_ENDPOINT");
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

#[test]
fn no_arguments_prints_help() {
    let sb = Sandbox::new();
    let out = sb.run(&[]);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("Usage"), "{text}");
    assert!(text.contains("search"));
}

#[test]
fn bad_flags_fail_with_usage_error() {
    let sb = Sandbox::new();
    let out = sb.run(&["search"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("required"), "{}", stderr(&out));
}

#[test]
fn index_search_and_status_flow() {
    let sb = Sandbox::new();
    let root = sb.root().to_str().unwrap();

    let missing = sb.run(&["search", "parse_widget", root]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("Local index not found"));

    let built = sb.run(&["index", "build", root]);
    assert!(built.status.success(), "{}", stderr(&built));
    assert!(stdout(&built).contains("Indexed"), "{}", stdout(&built));

    let found = sb.run(&["search", "parse_widget", root]);
    assert!(found.status.success(), "{}", stderr(&found));
    assert!(stdout(&found).contains("lib.rs"), "{}", stdout(&found));

    let json = sb.run(&["--json", "search", "parse_widget", root, "--max-count", "1"]);
    let parsed: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
    assert_eq!(parsed["results"].as_array().unwrap().len(), 1);

    let legacy = sb.run(&["parse_widget", root]);
    assert!(stdout(&legacy).contains("lib.rs"));

    let status = sb.run(&["--json", "index", "status"]);
    let parsed: serde_json::Value = serde_json::from_str(&stdout(&status)).unwrap();
    assert_eq!(parsed["indexed"], true);
    assert!(parsed["documents"].as_u64().unwrap() >= 1);
    let text_status = sb.run(&["index", "status"]);
    assert!(stdout(&text_status).contains("Index status: ready"));

    let updated = sb.run(&["--json", "index", "update", root]);
    assert!(updated.status.success());

    let cleared = sb.run(&["index", "clear"]);
    assert!(cleared.status.success());
    assert!(!sb.root().join(".ricecoder/.ricegrep/index").exists());
    let after = sb.run(&["index", "status"]);
    assert!(stdout(&after).contains("not built"));
    let after_json = sb.run(&["--json", "index", "clear"]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stdout(&after_json)).unwrap()["cleared"],
        true
    );
    let status_json = sb.run(&["--json", "index", "status"]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stdout(&status_json)).unwrap()["indexed"],
        false
    );
}

#[test]
fn files_and_replace_commands() {
    let sb = Sandbox::new();
    let root = sb.root().to_str().unwrap();
    let files = sb.run(&["files", &format!("{root}/*.txt"), root]);
    assert!(files.status.success());
    assert!(stdout(&files).contains("notes.txt"));
    assert!(!stdout(&files).contains("lib.rs"));

    let lib = sb.root().join("src/lib.rs");
    let preview = sb.run(&[
        "replace",
        "parse_widget",
        "parse_gizmo",
        lib.to_str().unwrap(),
        "--preview",
    ]);
    assert!(stdout(&preview).contains("parse_gizmo"));
    assert!(std::fs::read_to_string(&lib)
        .unwrap()
        .contains("parse_widget"));

    let guarded = sb.run(&[
        "replace",
        "parse_widget",
        "parse_gizmo",
        lib.to_str().unwrap(),
    ]);
    assert!(stdout(&guarded).contains("Use --force"));
    assert!(std::fs::read_to_string(&lib)
        .unwrap()
        .contains("parse_widget"));

    let forced = sb.run(&[
        "replace",
        "parse_widget",
        "parse_gizmo",
        lib.to_str().unwrap(),
        "--force",
    ]);
    assert!(forced.status.success());
    assert!(std::fs::read_to_string(&lib)
        .unwrap()
        .contains("parse_gizmo"));
}

#[test]
fn export_skills_in_json_and_yaml() {
    let sb = Sandbox::new();
    let json = sb.run(&["export-skills"]);
    let parsed: serde_json::Value = serde_json::from_str(&stdout(&json)).unwrap();
    assert_eq!(parsed.as_array().unwrap().len(), 6);
    let yaml = sb.run(&["export-skills", "--format", "yaml"]);
    assert!(stdout(&yaml).contains("name: grep"));
}

#[test]
fn health_requires_server_mode_and_stub_commands_exit_with_two() {
    let sb = Sandbox::new();
    let health = sb.run(&["health"]);
    assert_eq!(health.status.code(), Some(1));
    assert!(stderr(&health).contains("Server mode is disabled"));

    let down = sb.run(&[
        "--server",
        "--endpoint",
        "http://127.0.0.1:1",
        "--json",
        "health",
    ]);
    assert!(down.status.success());
    assert!(stdout(&down).contains("\"healthy\": false"));

    for stub in ["plugin", "process"] {
        let out = sb.run(&[stub]);
        assert_eq!(out.status.code(), Some(2), "{stub}");
        assert!(stderr(&out).contains("not yet implemented"));
    }
}

#[test]
fn install_and_uninstall_write_only_under_the_given_config_root() {
    let sb = Sandbox::new();
    let cfg = tempfile::tempdir().unwrap();
    let cfg_path = cfg.path().to_str().unwrap();
    let dry = sb.run(&[
        "install",
        "opencode",
        "--dry-run",
        "--config-root",
        cfg_path,
    ]);
    assert!(stdout(&dry).contains("Dry run"));
    assert_eq!(std::fs::read_dir(cfg.path()).unwrap().count(), 0);

    let install = sb.run(&["install", "opencode", "--force", "--config-root", cfg_path]);
    assert!(install.status.success());
    let file = cfg.path().join(".config/opencode/opencode.json");
    assert!(std::fs::read_to_string(&file).unwrap().contains("ricegrep"));

    let uninstall = sb.run(&[
        "uninstall",
        "opencode",
        "--force",
        "--config-root",
        cfg_path,
    ]);
    assert!(uninstall.status.success());
    assert!(!std::fs::read_to_string(&file)
        .unwrap()
        .contains("\"command\""));
    assert_eq!(std::fs::read_dir(sb.home.path()).unwrap().count(), 0);
}

#[test]
fn watch_with_timeout_exits_cleanly() {
    let sb = Sandbox::new();
    let root = sb.root().to_str().unwrap();
    let out = sb.run(&["watch", "--timeout", "0", root]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("Watching for changes"));
}

#[test]
fn mcp_server_answers_json_rpc_over_stdio() {
    let sb = Sandbox::new();
    let root = sb.root().to_str().unwrap().to_string();
    let mut child = sb
        .command(&["mcp", "--no-watch", &root])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let requests = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.to_string(),
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#.to_string(),
        format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"rice_grep","arguments":{{"pattern":"render_gadget","path":"{root}"}}}}}}"#
        ),
        r#"{"jsonrpc":"2.0","id":4,"method":"nope"}"#.to_string(),
    ];
    {
        let mut stdin = child.stdin.take().unwrap();
        for request in &requests {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let replies: Vec<serde_json::Value> = stdout(&output)
        .lines()
        .filter(|l| l.starts_with('{'))
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 4, "{}", stdout(&output));
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "ricegrep");
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 5);
    let text = replies[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Line 2: pub fn render_gadget() {}"), "{text}");
    assert_eq!(replies[3]["error"]["code"], -32601);
}

#[test]
fn e2e_command_runs_every_step_against_a_copied_workspace() {
    let sb = Sandbox::new();
    let report_dir = tempfile::tempdir().unwrap();
    let report = report_dir.path().join("report.json");
    let out = sb.run(&[
        "e2e",
        "--source",
        sb.root().to_str().unwrap(),
        "--output",
        report.to_str().unwrap(),
        "--config-root",
        report_dir.path().join("cfg").to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}\n{}", stdout(&out), stderr(&out));
    let parsed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(parsed["success"], true);
    let steps = parsed["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 12);
    assert!(steps.iter().all(|s| s["success"] == true));

    let missing = sb.run(&["e2e", "--source", "/definitely/not/here"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(stderr(&missing).contains("E2E source workspace not found"));
}
