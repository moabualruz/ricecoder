use super::*;
use tempfile::tempdir;

fn install_args(assistant: &str, root: &Path) -> (InstallArgs, Option<PathBuf>) {
    (
        InstallArgs {
            assistant: assistant.to_string(),
            dry_run: false,
            force: true,
        },
        Some(root.to_path_buf()),
    )
}

fn uninstall_args(assistant: &str, root: &Path) -> (UninstallArgs, Option<PathBuf>) {
    (
        UninstallArgs {
            assistant: assistant.to_string(),
            dry_run: false,
            force: true,
        },
        Some(root.to_path_buf()),
    )
}

#[tokio::test]
async fn codex_install_creates_missing_config_directory() {
    let root = tempdir().unwrap();
    run_install_with(install_args("codex", root.path()))
        .await
        .expect("install should create ~/.codex when absent");
    let written = std::fs::read_to_string(root.path().join(".codex/config.toml")).unwrap();
    assert!(written.contains("[mcp.servers.ricegrep]"));
    assert!(written.contains("command = \"ricegrep mcp\""));
}

#[tokio::test]
async fn factory_droid_uninstall_removes_what_install_wrote() {
    let root = tempdir().unwrap();
    run_install_with(install_args("factory-droid", root.path()))
        .await
        .unwrap();
    let settings = root.path().join(".factory/settings.json");
    let installed: Value =
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(
        installed["mcpServers"]["ricegrep"]["command"],
        serde_json::json!(["ricegrep", "mcp"])
    );

    run_uninstall_with(uninstall_args("factory-droid", root.path()))
        .await
        .unwrap();
    let after: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert!(
        after["mcpServers"].get("ricegrep").is_none(),
        "uninstall left the server entry behind: {after}"
    );
}

async fn run_install_with(args: (InstallArgs, Option<PathBuf>)) -> Result<()> {
    run_install(args.0, args.1).await
}

async fn run_uninstall_with(args: (UninstallArgs, Option<PathBuf>)) -> Result<()> {
    run_uninstall(args.0, args.1).await
}
