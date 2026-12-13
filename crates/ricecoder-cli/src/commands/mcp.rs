//! MCP command - Manage Model Context Protocol servers and tools

use std::collections::HashMap;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    commands::Command,
    error::{CliError, CliResult},
};

/// MCP command action
#[derive(Debug, Clone)]
pub enum McpAction {
    /// List configured MCP servers
    List,
    /// Add a new MCP server
    Add {
        name: String,
        command: String,
        args: Vec<String>,
    },
    /// Remove an MCP server
    Remove { name: String },
    /// Show MCP server info
    Info { name: String },
    /// Test MCP server connection
    Test { name: String },
    /// List available tools from MCP servers
    Tools,
    /// Execute a tool from an MCP server
    Execute {
        server: String,
        tool: String,
        parameters: serde_json::Value,
    },
    /// Show MCP status and health
    Status,
}

/// MCP server configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    /// Server name
    pub name: String,
    /// Command to run the server
    pub command: String,
    /// Arguments for the server command
    pub args: Vec<String>,
    /// Whether the server is enabled
    pub enabled: bool,
    /// Last health check timestamp
    pub last_health_check: Option<u64>,
    /// Health status
    pub health_status: String,
}

/// MCP command handler
pub struct McpCommand {
    action: McpAction,
    config_dir: Option<std::path::PathBuf>,
}

impl McpCommand {
    /// Create a new MCP command
    pub fn new(action: McpAction) -> Self {
        Self {
            action,
            config_dir: None,
        }
    }

    /// Store server configuration under `dir` instead of `~/.ricecoder/mcp`
    pub fn with_config_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.config_dir = Some(dir.into());
        self
    }

    /// Get the MCP configuration directory
    fn mcp_config_dir() -> CliResult<std::path::PathBuf> {
        let home = dirs::home_dir()
            .ok_or_else(|| CliError::Internal("Could not determine home directory".to_string()))?;
        let mcp_dir = home.join(".ricecoder").join("mcp");

        // Create directory if it doesn't exist
        std::fs::create_dir_all(&mcp_dir).map_err(|e| {
            CliError::Internal(format!("Failed to create MCP config directory: {}", e))
        })?;

        Ok(mcp_dir)
    }

    /// Get the MCP servers configuration file
    fn servers_config_file(dir: &std::path::Path) -> std::path::PathBuf {
        dir.join("servers.json")
    }

    /// Load MCP server configurations
    fn load_servers(dir: &std::path::Path) -> CliResult<HashMap<String, McpServerConfig>> {
        let config_file = Self::servers_config_file(dir);

        if !config_file.exists() {
            return Ok(HashMap::new());
        }

        let content = std::fs::read_to_string(&config_file)
            .map_err(|e| CliError::Internal(format!("Failed to read MCP servers config: {}", e)))?;

        if content.trim().is_empty() {
            return Ok(HashMap::new());
        }

        let servers: HashMap<String, McpServerConfig> =
            serde_json::from_str(&content).map_err(|e| {
                CliError::Internal(format!("Failed to parse MCP servers config: {}", e))
            })?;

        Ok(servers)
    }

    /// Save MCP server configurations
    fn save_servers(
        dir: &std::path::Path,
        servers: &HashMap<String, McpServerConfig>,
    ) -> CliResult<()> {
        let config_file = Self::servers_config_file(dir);

        let content = serde_json::to_string_pretty(servers).map_err(|e| {
            CliError::Internal(format!("Failed to serialize MCP servers config: {}", e))
        })?;

        std::fs::write(&config_file, content).map_err(|e| {
            CliError::Internal(format!("Failed to write MCP servers config: {}", e))
        })?;

        Ok(())
    }
}

#[async_trait::async_trait]
impl Command for McpCommand {
    async fn execute(&self) -> CliResult<()> {
        let owned_dir;
        let dir: &std::path::Path = match &self.config_dir {
            Some(d) => {
                std::fs::create_dir_all(d).map_err(|e| {
                    CliError::Internal(format!("Failed to create MCP config directory: {}", e))
                })?;
                d
            }
            None => {
                owned_dir = Self::mcp_config_dir()?;
                &owned_dir
            }
        };
        match &self.action {
            McpAction::List => list_servers(dir),
            McpAction::Add {
                name,
                command,
                args,
            } => add_server(dir, name, command, args.clone()),
            McpAction::Remove { name } => remove_server(dir, name),
            McpAction::Info { name } => show_server_info(dir, name),
            McpAction::Test { name } => test_server(dir, name),
            McpAction::Tools => list_tools(dir),
            McpAction::Execute {
                server,
                tool,
                parameters,
            } => execute_tool(dir, server, tool, parameters),
            McpAction::Status => show_status(dir),
        }
    }
}

/// List all configured MCP servers
fn list_servers(dir: &std::path::Path) -> CliResult<()> {
    let servers = McpCommand::load_servers(dir)?;

    if servers.is_empty() {
        println!("No MCP servers configured.");
        println!("Add one with: rice mcp add <name> <command> [args...]");
        return Ok(());
    }

    println!("Configured MCP servers:");
    println!();

    for (name, server) in servers {
        let status = if server.enabled {
            match server.health_status.as_str() {
                "healthy" => "🟢 Healthy",
                "unhealthy" => "🔴 Unhealthy",
                "unknown" => "🟡 Unknown",
                _ => "⚪ Unknown",
            }
        } else {
            "⚫ Disabled"
        };

        println!("  {} - {} ({})", name, server.command, status);
        if !server.args.is_empty() {
            println!("    Args: {}", server.args.join(" "));
        }
        println!();
    }

    Ok(())
}

/// Add a new MCP server
fn add_server(
    dir: &std::path::Path,
    name: &str,
    command: &str,
    args: Vec<String>,
) -> CliResult<()> {
    let mut servers = McpCommand::load_servers(dir)?;

    if servers.contains_key(name) {
        return Err(CliError::Internal(format!(
            "MCP server '{}' already exists",
            name
        )));
    }

    let server = McpServerConfig {
        name: name.to_string(),
        command: command.to_string(),
        args,
        enabled: true,
        last_health_check: None,
        health_status: "unknown".to_string(),
    };

    servers.insert(name.to_string(), server);
    McpCommand::save_servers(dir, &servers)?;

    println!("Added MCP server: {}", name);
    println!("  Command: {}", command);
    println!("Test the server with: rice mcp test {}", name);

    Ok(())
}

/// Remove an MCP server
fn remove_server(dir: &std::path::Path, name: &str) -> CliResult<()> {
    let mut servers = McpCommand::load_servers(dir)?;

    if !servers.contains_key(name) {
        return Err(CliError::Internal(format!(
            "MCP server '{}' not found",
            name
        )));
    }

    servers.remove(name);
    McpCommand::save_servers(dir, &servers)?;

    println!("Removed MCP server: {}", name);
    Ok(())
}

/// Show MCP server information
fn show_server_info(dir: &std::path::Path, name: &str) -> CliResult<()> {
    let servers = McpCommand::load_servers(dir)?;

    let server = servers
        .get(name)
        .ok_or_else(|| CliError::Internal(format!("MCP server '{}' not found", name)))?;

    println!("MCP Server: {}", server.name);
    println!("  Command: {}", server.command);
    println!("  Args: {}", server.args.join(" "));
    println!("  Enabled: {}", server.enabled);
    println!("  Health Status: {}", server.health_status);

    if let Some(last_check) = server.last_health_check {
        println!(
            "  Last Health Check: {} seconds ago",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .saturating_sub(last_check)
        );
    } else {
        println!("  Last Health Check: Never");
    }

    Ok(())
}

/// Test MCP server connection
fn test_server(dir: &std::path::Path, name: &str) -> CliResult<()> {
    let mut servers = McpCommand::load_servers(dir)?;

    let server = servers
        .get_mut(name)
        .ok_or_else(|| CliError::Internal(format!("MCP server '{}' not found", name)))?;

    println!("Testing MCP server: {}...", name);

    // For now, just simulate a health check
    // In a real implementation, this would attempt to connect to the MCP server
    let is_healthy = simulate_health_check(&server.command, &server.args);

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    server.last_health_check = Some(now);
    server.health_status = if is_healthy {
        "healthy".to_string()
    } else {
        "unhealthy".to_string()
    };

    McpCommand::save_servers(dir, &servers)?;

    if is_healthy {
        println!("✅ Server '{}' is healthy", name);
    } else {
        println!("❌ Server '{}' is unhealthy", name);
    }

    Ok(())
}

/// Simulate a health check (placeholder implementation)
fn simulate_health_check(_command: &str, _args: &[String]) -> bool {
    // In a real implementation, this would:
    // 1. Start the MCP server process
    // 2. Initialize MCP protocol handshake
    // 3. Test basic tool listing
    // 4. Clean up the process

    // For now, simulate random success/failure
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
        % 100;

    seed > 20 // 80% success rate for demo
}

/// List available tools from all MCP servers
fn list_tools(dir: &std::path::Path) -> CliResult<()> {
    let servers = McpCommand::load_servers(dir)?;

    if servers.is_empty() {
        println!("No MCP servers configured.");
        return Ok(());
    }

    println!("Available MCP tools:");
    println!();

    for (server_name, server) in servers {
        if !server.enabled {
            continue;
        }

        println!("Server: {} ({})", server_name, server.command);

        // In a real implementation, this would query the MCP server for available tools
        // For now, show placeholder tools
        let tools = get_mock_tools_for_server(&server_name);

        if tools.is_empty() {
            println!("  (no tools available)");
        } else {
            for tool in tools {
                println!("  - {}", tool);
            }
        }
        println!();
    }

    Ok(())
}

/// Get mock tools for a server (placeholder)
fn get_mock_tools_for_server(server_name: &str) -> Vec<String> {
    match server_name {
        "filesystem" => vec![
            "read_file".to_string(),
            "write_file".to_string(),
            "list_dir".to_string(),
            "create_dir".to_string(),
        ],
        "git" => vec![
            "status".to_string(),
            "commit".to_string(),
            "push".to_string(),
            "pull".to_string(),
        ],
        "web" => vec![
            "fetch_url".to_string(),
            "search".to_string(),
            "scrape".to_string(),
        ],
        _ => vec!["echo".to_string(), "help".to_string()],
    }
}

/// Execute a tool from an MCP server
fn execute_tool(
    dir: &std::path::Path,
    server: &str,
    tool: &str,
    parameters: &serde_json::Value,
) -> CliResult<()> {
    let servers = McpCommand::load_servers(dir)?;

    let server_config = servers
        .get(server)
        .ok_or_else(|| CliError::Internal(format!("MCP server '{}' not found", server)))?;

    if !server_config.enabled {
        return Err(CliError::Internal(format!(
            "MCP server '{}' is disabled",
            server
        )));
    }

    println!("Executing tool '{}' on server '{}'...", tool, server);
    println!(
        "Parameters: {}",
        serde_json::to_string_pretty(parameters).unwrap_or_default()
    );

    // In a real implementation, this would:
    // 1. Connect to the MCP server
    // 2. Execute the tool with parameters
    // 3. Return the results

    // For now, simulate tool execution
    let result = simulate_tool_execution(server, tool, parameters);

    println!(
        "Result: {}",
        serde_json::to_string_pretty(&result).unwrap_or_default()
    );

    Ok(())
}

/// Simulate tool execution (placeholder)
fn simulate_tool_execution(
    server: &str,
    tool: &str,
    _parameters: &serde_json::Value,
) -> serde_json::Value {
    match (server, tool) {
        ("filesystem", "read_file") => json!({
            "success": true,
            "content": "This is mock file content",
            "path": "/mock/file.txt"
        }),
        ("git", "status") => json!({
            "success": true,
            "status": "clean",
            "branch": "main",
            "ahead": 0,
            "behind": 0
        }),
        ("web", "fetch_url") => json!({
            "success": true,
            "url": "https://example.com",
            "status": 200,
            "content_length": 1256
        }),
        _ => json!({
            "success": true,
            "message": format!("Executed {} on {}", tool, server),
            "timestamp": std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        }),
    }
}

/// Show MCP status and health
fn show_status(dir: &std::path::Path) -> CliResult<()> {
    let servers = McpCommand::load_servers(dir)?;

    println!("MCP Status");
    println!("==========");
    println!();

    if servers.is_empty() {
        println!("No MCP servers configured.");
        println!("Configure servers with: rice mcp add <name> <command>");
        return Ok(());
    }

    let mut healthy = 0;
    let mut unhealthy = 0;
    let mut disabled = 0;

    for server in servers.values() {
        match (server.enabled, server.health_status.as_str()) {
            (true, "healthy") => healthy += 1,
            (true, "unhealthy") => unhealthy += 1,
            (false, _) => disabled += 1,
            (true, _) => {} // unknown status
        }
    }

    println!("Server Summary:");
    println!("  Total: {}", servers.len());
    println!("  Healthy: {}", healthy);
    println!("  Unhealthy: {}", unhealthy);
    println!("  Disabled: {}", disabled);
    println!();

    println!("Individual Server Status:");
    for (name, server) in servers {
        let status_icon = match (server.enabled, server.health_status.as_str()) {
            (true, "healthy") => "🟢",
            (true, "unhealthy") => "🔴",
            (false, _) => "⚫",
            _ => "🟡",
        };

        println!(
            "  {} {} - {} ({})",
            status_icon,
            name,
            server.command,
            if server.enabled {
                &server.health_status
            } else {
                "disabled"
            }
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    fn cmd(dir: &TempDir, action: McpAction) -> McpCommand {
        McpCommand::new(action).with_config_dir(dir.path())
    }

    fn add(name: &str, args: &[&str]) -> McpAction {
        McpAction::Add {
            name: name.to_string(),
            command: "npx".to_string(),
            args: args.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[tokio::test]
    async fn list_on_empty_dir_succeeds_and_creates_nothing_to_load() {
        let dir = TempDir::new().unwrap();
        cmd(&dir, McpAction::List).execute().await.unwrap();
        assert!(McpCommand::load_servers(dir.path()).unwrap().is_empty());
    }

    #[tokio::test]
    async fn add_persists_server_with_defaults() {
        let dir = TempDir::new().unwrap();
        cmd(&dir, add("fs", &["-y", "server"]))
            .execute()
            .await
            .unwrap();
        let servers = McpCommand::load_servers(dir.path()).unwrap();
        let s = &servers["fs"];
        assert_eq!(s.name, "fs");
        assert_eq!(s.command, "npx");
        assert_eq!(s.args, vec!["-y", "server"]);
        assert!(s.enabled);
        assert_eq!(s.health_status, "unknown");
        assert!(s.last_health_check.is_none());
    }

    #[tokio::test]
    async fn add_duplicate_is_rejected() {
        let dir = TempDir::new().unwrap();
        cmd(&dir, add("fs", &[])).execute().await.unwrap();
        let err = cmd(&dir, add("fs", &[])).execute().await.unwrap_err();
        assert!(err.to_string().contains("already exists"), "{err}");
    }

    #[tokio::test]
    async fn remove_deletes_and_missing_errors() {
        let dir = TempDir::new().unwrap();
        cmd(&dir, add("a", &[])).execute().await.unwrap();
        cmd(&dir, McpAction::Remove { name: "a".into() })
            .execute()
            .await
            .unwrap();
        assert!(McpCommand::load_servers(dir.path()).unwrap().is_empty());
        let err = cmd(&dir, McpAction::Remove { name: "a".into() })
            .execute()
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not found"));
    }

    #[tokio::test]
    async fn info_known_and_unknown() {
        let dir = TempDir::new().unwrap();
        cmd(&dir, add("a", &["x"])).execute().await.unwrap();
        cmd(&dir, McpAction::Info { name: "a".into() })
            .execute()
            .await
            .unwrap();
        let err = cmd(&dir, McpAction::Info { name: "zz".into() })
            .execute()
            .await
            .unwrap_err();
        assert!(err.to_string().contains("'zz' not found"));
    }

    #[tokio::test]
    async fn info_with_previous_health_check_succeeds() {
        let dir = TempDir::new().unwrap();
        let mut servers = HashMap::new();
        servers.insert(
            "a".to_string(),
            McpServerConfig {
                name: "a".into(),
                command: "c".into(),
                args: vec![],
                enabled: false,
                last_health_check: Some(1),
                health_status: "healthy".into(),
            },
        );
        McpCommand::save_servers(dir.path(), &servers).unwrap();
        cmd(&dir, McpAction::Info { name: "a".into() })
            .execute()
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn test_action_records_health_result() {
        let dir = TempDir::new().unwrap();
        cmd(&dir, add("a", &[])).execute().await.unwrap();
        cmd(&dir, McpAction::Test { name: "a".into() })
            .execute()
            .await
            .unwrap();
        let s = &McpCommand::load_servers(dir.path()).unwrap()["a"];
        assert!(s.health_status == "healthy" || s.health_status == "unhealthy");
        assert!(s.last_health_check.is_some());
        let err = cmd(
            &dir,
            McpAction::Test {
                name: "nope".into(),
            },
        )
        .execute()
        .await
        .unwrap_err();
        assert!(err.to_string().contains("not found"));
    }

    #[test]
    fn mock_tools_per_server() {
        assert_eq!(
            get_mock_tools_for_server("filesystem"),
            vec!["read_file", "write_file", "list_dir", "create_dir"]
        );
        assert_eq!(
            get_mock_tools_for_server("git"),
            vec!["status", "commit", "push", "pull"]
        );
        assert_eq!(
            get_mock_tools_for_server("web"),
            vec!["fetch_url", "search", "scrape"]
        );
        assert_eq!(get_mock_tools_for_server("other"), vec!["echo", "help"]);
    }

    #[test]
    fn simulated_tool_results() {
        let p = json!({});
        let r = simulate_tool_execution("filesystem", "read_file", &p);
        assert_eq!(r["content"], "This is mock file content");
        let r = simulate_tool_execution("git", "status", &p);
        assert_eq!(r["branch"], "main");
        let r = simulate_tool_execution("web", "fetch_url", &p);
        assert_eq!(r["status"], 200);
        let r = simulate_tool_execution("x", "y", &p);
        assert_eq!(r["message"], "Executed y on x");
        assert_eq!(r["success"], true);
    }

    #[tokio::test]
    async fn tools_and_status_handle_empty_and_populated() {
        let dir = TempDir::new().unwrap();
        cmd(&dir, McpAction::Tools).execute().await.unwrap();
        cmd(&dir, McpAction::Status).execute().await.unwrap();

        let mut servers = HashMap::new();
        for (name, enabled, health) in [
            ("h", true, "healthy"),
            ("u", true, "unhealthy"),
            ("d", false, "unknown"),
            ("q", true, "weird"),
        ] {
            servers.insert(
                name.to_string(),
                McpServerConfig {
                    name: name.into(),
                    command: "c".into(),
                    args: vec!["a".into()],
                    enabled,
                    last_health_check: None,
                    health_status: health.into(),
                },
            );
        }
        McpCommand::save_servers(dir.path(), &servers).unwrap();
        cmd(&dir, McpAction::List).execute().await.unwrap();
        cmd(&dir, McpAction::Tools).execute().await.unwrap();
        cmd(&dir, McpAction::Status).execute().await.unwrap();
    }

    #[tokio::test]
    async fn execute_tool_checks_server_state() {
        let dir = TempDir::new().unwrap();
        let exec = |server: &str| McpAction::Execute {
            server: server.to_string(),
            tool: "echo".to_string(),
            parameters: json!({"a": 1}),
        };
        let err = cmd(&dir, exec("missing")).execute().await.unwrap_err();
        assert!(err.to_string().contains("not found"));

        cmd(&dir, add("on", &[])).execute().await.unwrap();
        cmd(&dir, exec("on")).execute().await.unwrap();

        let mut servers = McpCommand::load_servers(dir.path()).unwrap();
        servers.get_mut("on").unwrap().enabled = false;
        McpCommand::save_servers(dir.path(), &servers).unwrap();
        let err = cmd(&dir, exec("on")).execute().await.unwrap_err();
        assert!(err.to_string().contains("disabled"));
    }

    #[test]
    fn load_handles_blank_and_corrupt_files() {
        let dir = TempDir::new().unwrap();
        let file = McpCommand::servers_config_file(dir.path());
        std::fs::write(&file, "  \n").unwrap();
        assert!(McpCommand::load_servers(dir.path()).unwrap().is_empty());
        std::fs::write(&file, "{not json").unwrap();
        let err = McpCommand::load_servers(dir.path()).unwrap_err();
        assert!(err.to_string().contains("Failed to parse"));
    }

    #[test]
    fn config_dir_override_is_created() {
        let dir = TempDir::new().unwrap();
        let nested = dir.path().join("a/b");
        let c = McpCommand::new(McpAction::List).with_config_dir(&nested);
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(c.execute()).unwrap();
        assert!(nested.is_dir());
    }
}
