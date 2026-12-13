use std::{path::Path, sync::Arc, time::Duration};

use ricecoder_mcp::{
    config::{CustomToolConfig, MCPServerConfig, PermissionConfig},
    error::Error,
    ConfigWatcher, MCPConfig, MCPConfigLoader, ToolRegistry,
};

fn server(id: &str, command: &str) -> MCPServerConfig {
    MCPServerConfig {
        id: id.into(),
        name: id.into(),
        command: command.into(),
        args: vec![],
        env: Default::default(),
        timeout_ms: 1000,
        auto_reconnect: false,
        max_retries: 1,
    }
}

fn write(dir: &Path, name: &str, c: &MCPConfig) {
    MCPConfigLoader::save_to_file(c, dir.join(name)).unwrap();
}

fn servers(list: Vec<MCPServerConfig>) -> MCPConfig {
    let mut c = MCPConfig::new();
    c.servers = list;
    c
}

fn watcher(dir: &Path) -> ConfigWatcher {
    ConfigWatcher::new(dir, Arc::new(ToolRegistry::new()))
}

#[tokio::test]
async fn initial_load_reads_and_validates_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    let w = watcher(dir.path());
    assert!(w.get_current_config().await.servers.is_empty());
    write(
        dir.path(),
        "mcp-servers.yaml",
        &servers(vec![server("a", "run")]),
    );
    w.load_initial_config().await.unwrap();
    assert_eq!(w.get_current_config().await.servers[0].id, "a");

    write(
        dir.path(),
        "mcp-servers.yaml",
        &servers(vec![server("a", "")]),
    );
    assert!(
        matches!(w.load_initial_config().await, Err(Error::ValidationError(m)) if m.contains("no command"))
    );
    assert_eq!(
        w.get_current_config().await.servers[0].command,
        "run",
        "invalid reload keeps the old config"
    );
}

#[tokio::test]
async fn manual_reload_picks_up_changes() {
    let dir = tempfile::tempdir().unwrap();
    let w = watcher(dir.path());
    w.reload_config().await.unwrap();
    write(
        dir.path(),
        "mcp-servers.yaml",
        &servers(vec![server("a", "run"), server("b", "run")]),
    );
    w.reload_config().await.unwrap();
    assert_eq!(w.get_current_config().await.servers.len(), 2);
    write(
        dir.path(),
        "mcp-servers.yaml",
        &servers(vec![server("a", "")]),
    );
    assert!(w.reload_config().await.is_err());
    assert_eq!(w.get_current_config().await.servers.len(), 2);
}

#[tokio::test]
async fn validate_new_config_loads_without_applying() {
    let dir = tempfile::tempdir().unwrap();
    let w = watcher(dir.path());
    let good = dir.path().join("candidate.json");
    MCPConfigLoader::save_to_file(&servers(vec![server("x", "run")]), &good).unwrap();
    assert_eq!(
        w.validate_new_config(&good).await.unwrap().servers[0].id,
        "x"
    );
    assert!(w.get_current_config().await.servers.is_empty());

    let bad = dir.path().join("bad.json");
    MCPConfigLoader::save_to_file(&servers(vec![server("", "run")]), &bad).unwrap();
    assert!(w.validate_new_config(&bad).await.is_err());
    assert!(w
        .validate_new_config(dir.path().join("missing.json"))
        .await
        .is_err());
}

#[tokio::test]
async fn watcher_applies_a_change_made_before_its_first_poll() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "mcp-servers.yaml",
        &servers(vec![server("a", "run")]),
    );
    let w = watcher(dir.path());
    w.load_initial_config().await.unwrap();

    let mut changed = servers(vec![server("a", "run")]);
    changed.permissions.push(PermissionConfig {
        pattern: "x*".into(),
        level: "deny".into(),
        agent_id: None,
    });
    write(
        dir.path(),
        "mcp-servers.yaml",
        &servers(vec![server("a", "run"), server("b", "run")]),
    );
    let handle = tokio::spawn({
        let w = w.clone();
        async move { w.watch_for_changes().await }
    });
    let applied = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if w.get_current_config().await.servers.len() == 2 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    handle.abort();
    assert!(applied.is_ok(), "watcher never applied the changed config");
    drop(changed);
}

#[tokio::test]
async fn change_detection_covers_servers_tools_and_permissions() {
    // Each variation is applied through reload + a fresh watcher poll indirectly: the public
    // observable is that the watcher adopts the new config only when something differs.
    let dir = tempfile::tempdir().unwrap();
    let mut base = servers(vec![server("a", "run")]);
    base.custom_tools.push(CustomToolConfig {
        id: "t".into(),
        name: "t".into(),
        description: "d".into(),
        category: "c".into(),
        parameters: vec![],
        return_type: "string".into(),
        handler: "h1".into(),
    });
    base.permissions.push(PermissionConfig {
        pattern: "p*".into(),
        level: "allow".into(),
        agent_id: None,
    });
    write(dir.path(), "mcp-servers.yaml", &base);
    write(dir.path(), "custom-tools.json", &base);
    write(dir.path(), "permissions.yaml", &base);
    let w = watcher(dir.path());
    w.load_initial_config().await.unwrap();

    let mut variants: Vec<(&str, MCPConfig)> = Vec::new();
    let mut v = base.clone();
    v.servers[0].timeout_ms = 2000;
    variants.push(("timeout", v));
    let mut v = base.clone();
    v.custom_tools[0].handler = "h2".into();
    variants.push(("handler", v));
    let mut v = base.clone();
    v.permissions[0].level = "deny".into();
    variants.push(("permission level", v));
    let mut v = base.clone();
    v.permissions.push(PermissionConfig {
        pattern: "q*".into(),
        level: "ask".into(),
        agent_id: None,
    });
    variants.push(("permission count", v));

    for (label, variant) in variants {
        write(dir.path(), "mcp-servers.yaml", &variant);
        write(dir.path(), "custom-tools.json", &variant);
        write(dir.path(), "permissions.yaml", &variant);
        let handle = tokio::spawn({
            let w = w.clone();
            async move { w.watch_for_changes().await }
        });
        let applied = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let cur = w.get_current_config().await;
                if cur.servers[0].timeout_ms == variant.servers[0].timeout_ms
                    && cur.custom_tools[0].handler == variant.custom_tools[0].handler
                    && cur.permissions.len() == variant.permissions.len()
                    && cur.permissions[0].level == variant.permissions[0].level
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        handle.abort();
        assert!(applied.is_ok(), "{label} change was not adopted");
        // restore the baseline for the next variation
        write(dir.path(), "mcp-servers.yaml", &base);
        write(dir.path(), "custom-tools.json", &base);
        write(dir.path(), "permissions.yaml", &base);
        w.reload_config().await.unwrap();
    }
}
