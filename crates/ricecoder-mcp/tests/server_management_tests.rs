#![allow(dead_code)]
mod common;

use std::{collections::HashSet, sync::Arc};

use common::{
    all_records, audit_pair, scripted_stdio_config, server_config, settle, TOOLS_RESPONSE,
};
use ricecoder_mcp::{
    error::Error,
    metadata::ToolSource,
    server_management::{
        FileSystemDiscoveryProvider, ServerConfig, ServerDiscoveryProvider, ServerManager,
        ServerState,
    },
    transport::{StdioConfig, TransportConfig, TransportType},
    MCPAuditLogger,
};

#[tokio::test]
async fn register_list_get_unregister_roundtrip() {
    let m = ServerManager::new();
    settle(&m).await;
    m.register_server(server_config("a")).await.unwrap();
    m.register_server(server_config("b")).await.unwrap();
    assert_eq!(m.list_servers().await.unwrap().len(), 2);
    let a = m.get_server("a").await.unwrap();
    assert_eq!(a.health.state, ServerState::Disconnected);
    assert_eq!(a.health.connection_attempts, 0);
    assert!(a.transport.is_none());
    m.unregister_server("a").await.unwrap();
    assert!(matches!(m.get_server("a").await, Err(Error::ServerNotFound(id)) if id == "a"));
    assert!(matches!(
        m.unregister_server("a").await,
        Err(Error::ServerNotFound(_))
    ));
    assert_eq!(m.list_servers().await.unwrap().len(), 1);
}

#[tokio::test]
async fn unknown_server_operations_report_not_found() {
    let m = ServerManager::default();
    assert!(matches!(
        m.start_server("x").await,
        Err(Error::ServerNotFound(_))
    ));
    assert!(matches!(
        m.stop_server("x").await,
        Err(Error::ServerNotFound(_))
    ));
    assert!(matches!(
        m.restart_server("x").await,
        Err(Error::ServerNotFound(_))
    ));
    assert!(matches!(
        m.enable_tool("x", "t").await,
        Err(Error::ServerNotFound(_))
    ));
    assert!(matches!(
        m.disable_tool("x", "t").await,
        Err(Error::ServerNotFound(_))
    ));
    assert!(matches!(
        m.is_tool_enabled("x", "t").await,
        Err(Error::ServerNotFound(_))
    ));
}

#[tokio::test]
async fn start_server_discovers_tools_from_stdio_server() {
    let m = ServerManager::new();
    settle(&m).await;
    m.register_server(scripted_stdio_config("s", TOOLS_RESPONSE))
        .await
        .unwrap();
    m.start_server("s").await.unwrap();
    let reg = m.get_server("s").await.unwrap();
    assert_eq!(reg.health.state, ServerState::Connected);
    assert_eq!(reg.health.connection_attempts, 1);
    assert_eq!(reg.health.tools_available, 2);
    assert!(reg.health.last_seen.is_some());
    assert!(reg.transport.is_some());

    let grep = reg.tools.iter().find(|t| t.id == "grep").unwrap();
    assert_eq!(grep.description, "search");
    assert_eq!(grep.category, "s");
    assert_eq!(grep.server_id.as_deref(), Some("s"));
    assert!(matches!(&grep.source, ToolSource::Mcp(id) if id == "s"));
    let pattern = grep
        .parameters
        .iter()
        .find(|p| p.name == "pattern")
        .unwrap();
    assert!(pattern.required);
    assert_eq!(pattern.type_, "string");
    assert_eq!(pattern.description, "regex");
    let limit = grep.parameters.iter().find(|p| p.name == "limit").unwrap();
    assert!(!limit.required);
    assert_eq!(limit.default, Some(serde_json::json!(5)));
    let bare = reg.tools.iter().find(|t| t.id == "bare").unwrap();
    assert!(bare.parameters.is_empty());
    assert_eq!(bare.description, "");

    // starting again while connected is a no-op
    m.start_server("s").await.unwrap();
    assert_eq!(
        m.get_server("s").await.unwrap().health.connection_attempts,
        1
    );
}

#[tokio::test]
async fn stop_and_restart_cycle_states() {
    let m = ServerManager::new();
    settle(&m).await;
    m.register_server(scripted_stdio_config("s", TOOLS_RESPONSE))
        .await
        .unwrap();
    // stopping a never-started server is a no-op
    m.stop_server("s").await.unwrap();
    assert_eq!(
        m.get_server("s").await.unwrap().health.state,
        ServerState::Disconnected
    );
    m.start_server("s").await.unwrap();
    m.stop_server("s").await.unwrap();
    let reg = m.get_server("s").await.unwrap();
    assert_eq!(reg.health.state, ServerState::Stopped);
    assert!(reg.transport.is_none());
    m.restart_server("s").await.unwrap();
    let reg = m.get_server("s").await.unwrap();
    assert_eq!(reg.health.state, ServerState::Connected);
    assert_eq!(reg.health.connection_attempts, 2);
}

#[tokio::test]
async fn auto_start_connects_on_registration() {
    let m = ServerManager::new();
    settle(&m).await;
    let mut cfg = scripted_stdio_config("auto", TOOLS_RESPONSE);
    cfg.auto_start = true;
    m.register_server(cfg).await.unwrap();
    assert_eq!(
        m.get_server("auto").await.unwrap().health.state,
        ServerState::Connected
    );
}

#[tokio::test]
async fn server_error_during_discovery_still_starts_without_tools() {
    let m = ServerManager::new();
    settle(&m).await;
    let err = r#"{"type":"error","data":{"id":"x","error":{"code":-32601,"message":"nope","data":null}}}"#;
    m.register_server(scripted_stdio_config("s", err))
        .await
        .unwrap();
    m.start_server("s").await.unwrap();
    let reg = m.get_server("s").await.unwrap();
    assert_eq!(reg.health.state, ServerState::Connected);
    assert!(reg.tools.is_empty());
}

#[tokio::test]
async fn start_with_unspawnable_command_marks_error_state() {
    let m = ServerManager::new();
    settle(&m).await;
    let mut cfg = server_config("bad");
    cfg.transport_config = TransportConfig {
        transport_type: TransportType::Stdio,
        stdio_config: Some(StdioConfig {
            command: "/definitely/not/a/binary".into(),
            args: vec![],
        }),
        http_config: None,
        sse_config: None,
    };
    m.register_server(cfg).await.unwrap();
    assert!(m.start_server("bad").await.is_err());
    let reg = m.get_server("bad").await.unwrap();
    assert_eq!(reg.health.state, ServerState::Error);
    assert!(reg
        .health
        .last_error
        .unwrap()
        .contains("Transport creation failed"));
}

#[tokio::test]
async fn http_server_without_receive_support_starts_without_tools() {
    let (url, mut rx) = common::spawn_http_server(200, "application/json", "{}").await;
    let m = ServerManager::new();
    settle(&m).await;
    let mut cfg = server_config("h");
    cfg.transport_config.http_config.as_mut().unwrap().base_url = url;
    m.register_server(cfg).await.unwrap();
    m.start_server("h").await.unwrap();
    assert_eq!(
        rx.recv().await.unwrap().request_line,
        "POST /tools/list HTTP/1.1"
    );
    assert!(m.get_server("h").await.unwrap().tools.is_empty());
}

#[tokio::test]
async fn reconnection_replaces_transport_and_rediscovers_tools() {
    let m = ServerManager::new();
    settle(&m).await;
    let cfg = scripted_stdio_config("s", TOOLS_RESPONSE);
    m.register_server(cfg.clone()).await.unwrap();
    m.attempt_reconnection("s", &cfg).await.unwrap();
    let reg = m.get_server("s").await.unwrap();
    assert_eq!(reg.health.state, ServerState::Connected);
    assert_eq!(reg.health.tools_available, 2);
    assert_eq!(reg.health.connection_attempts, 1);

    let mut bad = cfg.clone();
    bad.transport_config.stdio_config.as_mut().unwrap().command = "/no/such".into();
    assert!(m.attempt_reconnection("s", &bad).await.is_err());
    let reg = m.get_server("s").await.unwrap();
    assert_eq!(reg.health.connection_attempts, 2);
    assert!(reg
        .health
        .last_error
        .unwrap()
        .contains("Transport creation failed"));

    // tool discovery failure after reconnection marks Error
    let mut http = server_config("s");
    http.transport_config.http_config.as_mut().unwrap().base_url = "http://127.0.0.1:1".into();
    assert!(m.attempt_reconnection("s", &http).await.is_err());
    let reg = m.get_server("s").await.unwrap();
    assert_eq!(reg.health.state, ServerState::Error);
    assert!(reg
        .health
        .last_error
        .unwrap()
        .contains("Tool discovery failed"));

    // unknown server id during reconnection
    let err = m.attempt_reconnection("ghost", &cfg).await.unwrap_err();
    assert!(matches!(err, Error::ServerError(_)));
}

#[tokio::test]
async fn audit_logger_records_manager_operations() {
    let (logger, storage) = audit_pair();
    let m = ServerManager::with_audit_logger(Arc::new(MCPAuditLogger::new(logger)));
    settle(&m).await;
    m.register_server(scripted_stdio_config("s", TOOLS_RESPONSE))
        .await
        .unwrap();
    m.start_server("s").await.unwrap();
    m.stop_server("s").await.unwrap();
    m.unregister_server("s").await.unwrap();
    let actions: Vec<String> = all_records(&storage)
        .await
        .into_iter()
        .filter(|r| r.resource == "mcp_server:s")
        .map(|r| r.action)
        .collect();
    assert_eq!(
        actions,
        [
            "server_register",
            "server_connect",
            "server_disconnect",
            "server_unregister"
        ]
    );
}

#[tokio::test]
async fn tool_enablement_is_tracked_per_server() {
    let m = ServerManager::new();
    settle(&m).await;
    m.register_server(server_config("a")).await.unwrap();
    m.register_server(server_config("b")).await.unwrap();
    m.enable_tool("a", "grep").await.unwrap();
    assert!(m.is_tool_enabled("a", "grep").await.unwrap());
    assert!(!m.is_tool_enabled("b", "grep").await.unwrap());
    m.disable_tool("a", "grep").await.unwrap();
    assert!(!m.is_tool_enabled("a", "grep").await.unwrap());
}

fn sample_config_json(id: &str) -> String {
    serde_json::to_string(&server_config(id)).unwrap()
}

#[tokio::test]
async fn filesystem_discovery_reads_json_and_yaml_and_skips_junk() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("one.json"), sample_config_json("one")).unwrap();
    let yaml = serde_yaml::to_string(&server_config("two")).unwrap();
    std::fs::write(dir.path().join("two.yaml"), &yaml).unwrap();
    std::fs::write(dir.path().join("three.yml"), yaml.replace("two", "three")).unwrap();
    std::fs::write(dir.path().join("broken.json"), "{nope").unwrap();
    std::fs::write(dir.path().join("note.txt"), "ignored").unwrap();
    std::fs::create_dir(dir.path().join("sub.json")).unwrap();

    let provider = FileSystemDiscoveryProvider::new(vec![
        dir.path().to_path_buf(),
        dir.path().join("does-not-exist"),
    ]);
    let found = provider.discover_servers().await.unwrap();
    let ids: HashSet<String> = found.iter().map(|d| d.server_id.clone()).collect();
    assert_eq!(
        ids,
        HashSet::from(["one".to_string(), "two".to_string(), "three".to_string()])
    );
    assert!(found.iter().all(|d| d.tools.is_empty()));
    assert!(found.iter().any(|d| d.server_name == "one-name"));

    let mut m = ServerManager::new();
    assert!(m.discover_servers().await.unwrap().is_empty());
    m.add_discovery_provider(Box::new(provider));
    assert_eq!(m.discover_servers().await.unwrap().len(), 3);
}

#[tokio::test]
async fn parse_server_config_rejects_unsupported_and_invalid_files() {
    let dir = tempfile::tempdir().unwrap();
    let p = FileSystemDiscoveryProvider::new(vec![]);
    let toml = dir.path().join("c.toml");
    std::fs::write(&toml, "x=1").unwrap();
    assert!(matches!(
        p.parse_server_config(&toml).await,
        Err(Error::ValidationError(_))
    ));
    let bad_yaml = dir.path().join("c.yaml");
    std::fs::write(&bad_yaml, "id: [").unwrap();
    assert!(matches!(
        p.parse_server_config(&bad_yaml).await,
        Err(Error::ConfigError(_))
    ));
    let bad_json = dir.path().join("c.json");
    std::fs::write(&bad_json, "{").unwrap();
    assert!(matches!(
        p.parse_server_config(&bad_json).await,
        Err(Error::SerializationError(_))
    ));
    assert!(matches!(
        p.parse_server_config(&dir.path().join("missing.json"))
            .await,
        Err(Error::IoError(_))
    ));
    let ok = dir.path().join("ok.json");
    std::fs::write(&ok, sample_config_json("ok")).unwrap();
    assert_eq!(p.parse_server_config(&ok).await.unwrap().id, "ok");
}

#[test]
fn default_search_paths_provider_constructs() {
    let _ = FileSystemDiscoveryProvider::with_default_paths();
    let cfg: ServerConfig = serde_json::from_str(&sample_config_json("x")).unwrap();
    assert_eq!(cfg.max_reconnect_attempts, 1);
}
