use super::*;
use serde_json::json;
use tempfile::tempdir;

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn set_json_path_creates_nested_objects() {
    let mut config = json!({});
    set_json_path(&mut config, "a.b.c", json!(1)).unwrap();
    assert_eq!(config, json!({"a": {"b": {"c": 1}}}));
}

#[test]
fn set_json_path_preserves_siblings_and_overwrites_leaf() {
    let mut config = json!({"a": {"keep": true, "b": 1}});
    set_json_path(&mut config, "a.b", json!("new")).unwrap();
    assert_eq!(config, json!({"a": {"keep": true, "b": "new"}}));
}

#[test]
fn set_json_path_replaces_non_object_intermediates() {
    let mut config = json!({"a": 5});
    set_json_path(&mut config, "a.b", json!(true)).unwrap();
    assert_eq!(config, json!({"a": {"b": true}}));

    let mut scalar = json!(3);
    set_json_path(&mut scalar, "x", json!(1)).unwrap();
    assert_eq!(scalar, json!({"x": 1}));
}

#[test]
fn remove_json_path_deletes_only_the_leaf() {
    let mut config = json!({"a": {"b": 1, "c": 2}});
    remove_json_path(&mut config, "a.b").unwrap();
    assert_eq!(config, json!({"a": {"c": 2}}));
}

#[test]
fn remove_json_path_ignores_missing_or_non_object_paths() {
    let mut config = json!({"a": 1});
    remove_json_path(&mut config, "x.y.z").unwrap();
    remove_json_path(&mut config, "a.b").unwrap();
    remove_json_path(&mut config, "missing").unwrap();
    assert_eq!(config, json!({"a": 1}));
}

#[test]
fn edit_json_file_creates_parents_and_merges_into_existing_content() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("deep/nested/config.json");
    edit_json_file(&file, "mcp.ricegrep", json!({"enabled": true})).unwrap();
    assert_eq!(
        read_json(&file),
        json!({"mcp": {"ricegrep": {"enabled": true}}})
    );

    edit_json_file(&file, "mcp.other", json!(1)).unwrap();
    assert_eq!(
        read_json(&file),
        json!({"mcp": {"ricegrep": {"enabled": true}, "other": 1}})
    );
}

#[test]
fn edit_json_file_rejects_invalid_json_without_clobbering_it() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("broken.json");
    std::fs::write(&file, "{not json").unwrap();
    assert!(edit_json_file(&file, "a", json!(1)).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{not json");
}

#[test]
fn remove_from_json_file_handles_missing_file_and_existing_keys() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("cfg.json");
    remove_from_json_file(&file, "a.b").unwrap();
    assert!(!file.exists(), "removal must not create the file");

    std::fs::write(&file, r#"{"a":{"b":1,"c":2}}"#).unwrap();
    remove_from_json_file(&file, "a.b").unwrap();
    assert_eq!(read_json(&file), json!({"a": {"c": 2}}));
}

#[test]
fn resolve_config_root_prefers_override() {
    let explicit = Some(PathBuf::from("/some/root"));
    assert_eq!(
        resolve_config_root(&explicit).unwrap(),
        PathBuf::from("/some/root")
    );
}

fn install(assistant: &str, root: &Path, dry_run: bool, force: bool) -> InstallArgs {
    InstallArgs {
        assistant: assistant.into(),
        dry_run,
        force,
        config_root: Some(root.to_path_buf()),
    }
}

fn uninstall(assistant: &str, root: &Path, dry_run: bool, force: bool) -> UninstallArgs {
    UninstallArgs {
        assistant: assistant.into(),
        dry_run,
        force,
        config_root: Some(root.to_path_buf()),
    }
}

#[tokio::test]
async fn install_without_force_or_with_dry_run_touches_nothing() {
    let root = tempdir().unwrap();
    run_install(install("opencode", root.path(), false, false))
        .await
        .unwrap();
    run_install(install("opencode", root.path(), true, true))
        .await
        .unwrap();
    run_uninstall(uninstall("opencode", root.path(), false, false))
        .await
        .unwrap();
    run_uninstall(uninstall("opencode", root.path(), true, true))
        .await
        .unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn unknown_assistant_is_a_noop() {
    let root = tempdir().unwrap();
    run_install(install("emacs", root.path(), false, true))
        .await
        .unwrap();
    run_uninstall(uninstall("emacs", root.path(), false, true))
        .await
        .unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn opencode_round_trip() {
    let root = tempdir().unwrap();
    let file = root.path().join(".config/opencode/opencode.json");
    run_install(install("opencode", root.path(), false, true))
        .await
        .unwrap();
    assert_eq!(
        read_json(&file),
        json!({"mcp": {"ricegrep": {"type": "local", "command": ["ricegrep", "mcp"], "enabled": true}}})
    );
    run_uninstall(uninstall("opencode", root.path(), false, true))
        .await
        .unwrap();
    assert_eq!(read_json(&file), json!({"mcp": {}}));
}

#[tokio::test]
async fn claude_round_trip_uses_wildcard_project_key() {
    let root = tempdir().unwrap();
    let file = root.path().join(".claude.json");
    run_install(install("claude", root.path(), false, true))
        .await
        .unwrap();
    assert_eq!(
        read_json(&file)["projects"]["*"]["mcpServers"]["ricegrep"],
        json!({"command": "ricegrep", "args": ["mcp"]})
    );
    run_uninstall(uninstall("claude", root.path(), false, true))
        .await
        .unwrap();
    assert!(read_json(&file)["projects"]["*"]["mcpServers"]
        .get("ricegrep")
        .is_none());
}

#[tokio::test]
async fn codex_install_is_idempotent_and_uninstall_strips_entries() {
    let root = tempdir().unwrap();
    let file = root.path().join(".codex/config.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "model = \"x\"\n").unwrap();

    run_install(install("codex", root.path(), false, true))
        .await
        .unwrap();
    run_install(install("codex", root.path(), false, true))
        .await
        .unwrap();
    let installed = std::fs::read_to_string(&file).unwrap();
    assert_eq!(installed.matches("[mcp.servers.ricegrep]").count(), 1);
    assert!(installed.starts_with("model = \"x\""));

    run_uninstall(uninstall("codex", root.path(), false, true))
        .await
        .unwrap();
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(after.contains("model = \"x\""));
    assert!(!after.contains("ricegrep"));
}

#[tokio::test]
async fn codex_uninstall_without_config_succeeds() {
    let root = tempdir().unwrap();
    run_uninstall(uninstall("codex", root.path(), false, true))
        .await
        .unwrap();
    assert!(!root.path().join(".codex").exists());
}

#[tokio::test]
async fn install_surfaces_invalid_existing_config() {
    let root = tempdir().unwrap();
    let file = root.path().join(".claude.json");
    std::fs::write(&file, "][").unwrap();
    assert!(run_install(install("claude", root.path(), false, true))
        .await
        .is_err());
    assert!(run_uninstall(uninstall("claude", root.path(), false, true))
        .await
        .is_err());
}
