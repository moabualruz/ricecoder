//! End-to-end tests that spawn the `rice` binary with an isolated home directory.

use std::process::{Command, Output};

use tempfile::TempDir;

fn rice(home: &TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rice"))
        .args(args)
        .env("RICECODER_HOME", home.path())
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("NO_COLOR", "1")
        .current_dir(home.path())
        .output()
        .expect("failed to spawn rice")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn version_flag_prints_package_version() {
    let home = TempDir::new().unwrap();
    let out = rice(&home, &["--version"]);
    assert!(out.status.success());
    assert!(stdout(&out).contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn help_command_prints_main_help() {
    let home = TempDir::new().unwrap();
    let out = rice(&home, &["help"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("RiceCoder - Spec-Driven Code Generation"));
}

#[test]
fn unknown_subcommand_fails_with_usage_error() {
    let home = TempDir::new().unwrap();
    let out = rice(&home, &["definitely-not-a-command"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("unrecognized subcommand"));
}

#[test]
fn failing_command_prints_user_message_and_exits_one() {
    let home = TempDir::new().unwrap();
    let out = rice(&home, &["gen", "no-such-spec.md"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("no-such-spec.md"), "{}", stderr(&out));
}

#[test]
fn first_run_creates_global_storage_under_home() {
    let home = TempDir::new().unwrap();
    let out = rice(&home, &["help"]);
    assert!(out.status.success());
    assert!(
        std::fs::read_dir(home.path()).unwrap().next().is_some(),
        "first-run setup should populate RICECODER_HOME"
    );
}

#[test]
fn init_then_gen_round_trip() {
    let home = TempDir::new().unwrap();
    let project = home.path().join("proj");
    let out = rice(
        &home,
        &["init", project.to_str().unwrap(), "--provider", "ollama"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let cfg = std::fs::read_to_string(project.join(".agent/ricecoder.toml")).unwrap();
    assert!(cfg.contains("default = \"ollama\""));

    let spec = project.join(".agent/example-spec.md");
    let out = rice(&home, &["gen", spec.to_str().unwrap()]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("Code generation complete"));
}

#[test]
fn completions_emit_a_script() {
    let home = TempDir::new().unwrap();
    let out = rice(&home, &["completions", "bash"]);
    assert!(out.status.success());
    assert!(stdout(&out).contains("rice"));
    let out = rice(&home, &["completions", "klingon"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn quiet_and_verbose_flags_are_accepted() {
    let home = TempDir::new().unwrap();
    assert!(rice(&home, &["-q", "help"]).status.success());
    assert!(rice(&home, &["-v", "help"]).status.success());
}
