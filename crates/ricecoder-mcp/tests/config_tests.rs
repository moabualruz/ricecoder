use std::collections::HashMap;

use ricecoder_mcp::{
    config::{CustomToolConfig, MCPServerConfig, ParameterConfig, PermissionConfig},
    error::Error,
    MCPConfig, MCPConfigLoader,
};
use ricecoder_storage::types::ConfigFormat;

fn server(id: &str, command: &str) -> MCPServerConfig {
    MCPServerConfig {
        id: id.into(),
        name: format!("{id} name"),
        command: command.into(),
        args: vec!["--x".into()],
        env: HashMap::from([("K".to_string(), "V".to_string())]),
        timeout_ms: 1000,
        auto_reconnect: true,
        max_retries: 2,
    }
}

fn tool(id: &str, handler: &str) -> CustomToolConfig {
    CustomToolConfig {
        id: id.into(),
        name: id.into(),
        description: "d".into(),
        category: "c".into(),
        parameters: vec![ParameterConfig {
            name: "p".into(),
            type_: "string".into(),
            description: "pd".into(),
            required: true,
            default: Some(serde_json::json!("x")),
        }],
        return_type: "string".into(),
        handler: handler.into(),
    }
}

fn perm(pattern: &str, level: &str, agent: Option<&str>) -> PermissionConfig {
    PermissionConfig {
        pattern: pattern.into(),
        level: level.into(),
        agent_id: agent.map(String::from),
    }
}

fn sample() -> MCPConfig {
    let mut c = MCPConfig::default();
    c.add_server(server("s1", "run"));
    c.add_custom_tool(tool("t1", "h::t1"));
    c.add_permission(perm("*", "allow", None));
    c
}

#[test]
fn save_and_load_round_trip_in_yaml_and_json() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["c.yaml", "c.yml", "c.json"] {
        let path = dir.path().join(name);
        MCPConfigLoader::save_to_file(&sample(), &path).unwrap();
        let back = MCPConfigLoader::load_from_file(&path).unwrap();
        assert_eq!(back.servers.len(), 1, "{name}");
        assert_eq!(back.servers[0].env["K"], "V");
        assert_eq!(back.servers[0].args, ["--x"]);
        assert_eq!(
            back.custom_tools[0].parameters[0].default,
            Some(serde_json::json!("x"))
        );
        assert_eq!(back.permissions[0].level, "allow");
    }
}

#[test]
fn load_and_save_report_file_errors() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        MCPConfigLoader::load_from_file(dir.path().join("missing.yaml")),
        Err(Error::ConfigError(m)) if m.contains("Failed to read")
    ));
    let noext = dir.path().join("noext");
    std::fs::write(&noext, "{}").unwrap();
    assert!(matches!(
        MCPConfigLoader::load_from_file(&noext),
        Err(Error::ConfigError(m)) if m.contains("no extension")
    ));
    let toml = dir.path().join("c.toml");
    std::fs::write(&toml, "").unwrap();
    assert!(matches!(
        MCPConfigLoader::load_from_file(&toml),
        Err(Error::ConfigError(m)) if m.contains("Unsupported")
    ));
    assert!(matches!(
        MCPConfigLoader::save_to_file(&sample(), &noext),
        Err(Error::ConfigError(m)) if m.contains("no extension")
    ));
    assert!(matches!(
        MCPConfigLoader::save_to_file(&sample(), dir.path().join("c.toml")),
        Err(Error::ConfigError(m)) if m.contains("Unsupported")
    ));
    assert!(matches!(
        MCPConfigLoader::save_to_file(&sample(), dir.path().join("no-dir").join("c.json")),
        Err(Error::ConfigError(m)) if m.contains("Failed to write")
    ));
}

#[test]
fn load_from_string_handles_each_format() {
    let json = serde_json::to_string(&sample()).unwrap();
    assert_eq!(
        MCPConfigLoader::load_from_string(&json, ConfigFormat::Json)
            .unwrap()
            .servers
            .len(),
        1
    );
    assert_eq!(
        MCPConfigLoader::load_from_string(&json, ConfigFormat::Jsonc)
            .unwrap()
            .servers
            .len(),
        1
    );
    let yaml = serde_yaml::to_string(&sample()).unwrap();
    assert_eq!(
        MCPConfigLoader::load_from_string(&yaml, ConfigFormat::Yaml)
            .unwrap()
            .permissions
            .len(),
        1
    );
    for (text, fmt, needle) in [
        ("{", ConfigFormat::Json, "JSON"),
        ("{", ConfigFormat::Jsonc, "JSONC"),
        ("servers: [", ConfigFormat::Yaml, "YAML"),
        ("", ConfigFormat::Toml, "TOML"),
    ] {
        assert!(matches!(
            MCPConfigLoader::load_from_string(text, fmt),
            Err(Error::ConfigValidationError(m)) if m.contains(needle)
        ));
    }
}

#[test]
fn validate_rejects_empty_identifiers_and_handlers() {
    assert!(MCPConfigLoader::validate(&sample()).is_ok());
    let mut c = sample();
    c.servers[0].id.clear();
    assert!(
        matches!(MCPConfigLoader::validate(&c), Err(Error::ValidationError(m)) if m.contains("Server ID"))
    );
    let mut c = sample();
    c.servers[0].command.clear();
    assert!(
        matches!(MCPConfigLoader::validate(&c), Err(Error::ValidationError(m)) if m.contains("no command"))
    );
    let mut c = sample();
    c.custom_tools[0].id.clear();
    assert!(
        matches!(MCPConfigLoader::validate(&c), Err(Error::ValidationError(m)) if m.contains("tool ID"))
    );
    let mut c = sample();
    c.custom_tools[0].handler.clear();
    assert!(
        matches!(MCPConfigLoader::validate(&c), Err(Error::ValidationError(m)) if m.contains("no handler"))
    );
    let mut c = sample();
    c.permissions[0].pattern.clear();
    assert!(
        matches!(MCPConfigLoader::validate(&c), Err(Error::ValidationError(m)) if m.contains("pattern"))
    );
}

fn write_section(dir: &std::path::Path, file: &str, c: &MCPConfig) {
    MCPConfigLoader::save_to_file(c, dir.join(file)).unwrap();
}

fn only_servers(servers: Vec<MCPServerConfig>) -> MCPConfig {
    let mut c = MCPConfig::new();
    c.servers = servers;
    c
}

#[test]
fn load_from_directory_reads_each_section_with_format_fallbacks() {
    let dir = tempfile::tempdir().unwrap();
    assert!(MCPConfigLoader::load_from_directory(dir.path())
        .unwrap()
        .servers
        .is_empty());

    write_section(
        dir.path(),
        "mcp-servers.json",
        &only_servers(vec![server("j", "run")]),
    );
    let mut tools = MCPConfig::new();
    tools.custom_tools.push(tool("t", "h"));
    write_section(dir.path(), "custom-tools.json", &tools);
    let mut perms = MCPConfig::new();
    perms.permissions.push(perm("a*", "ask", None));
    write_section(dir.path(), "permissions.json", &perms);

    let c = MCPConfigLoader::load_from_directory(dir.path()).unwrap();
    assert_eq!(c.servers[0].id, "j");
    assert_eq!(c.custom_tools[0].id, "t");
    assert_eq!(c.permissions[0].pattern, "a*");

    // yaml wins over json when both exist
    write_section(
        dir.path(),
        "mcp-servers.yaml",
        &only_servers(vec![server("y", "run")]),
    );
    let mut perms = MCPConfig::new();
    perms.permissions.push(perm("b*", "deny", None));
    write_section(dir.path(), "permissions.yaml", &perms);
    let c = MCPConfigLoader::load_from_directory(dir.path()).unwrap();
    assert_eq!(c.servers.len(), 1);
    assert_eq!(c.servers[0].id, "y");
    assert_eq!(c.permissions[0].pattern, "b*");
}

#[test]
fn custom_tools_load_from_markdown_frontmatter_and_plain_yaml() {
    let tool_yaml = "- id: md\n  name: Md\n  description: d\n  category: c\n  parameters: []\n  return_type: string\n  handler: h\n";
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("custom-tools.md"),
        format!("---\n{tool_yaml}---\n# Notes\n"),
    )
    .unwrap();
    let c = MCPConfigLoader::load_from_directory(dir.path()).unwrap();
    assert_eq!(c.custom_tools.len(), 1);
    assert_eq!(c.custom_tools[0].id, "md");

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("custom-tools.md"), tool_yaml).unwrap();
    assert_eq!(
        MCPConfigLoader::load_from_directory(dir.path())
            .unwrap()
            .custom_tools[0]
            .handler,
        "h"
    );

    // invalid markdown content is skipped, not fatal
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("custom-tools.md"),
        "---\nnot: [valid\n---\n",
    )
    .unwrap();
    assert!(MCPConfigLoader::load_from_directory(dir.path())
        .unwrap()
        .custom_tools
        .is_empty());
}

#[test]
fn precedence_project_overrides_user_and_tools_accumulate() {
    let user = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();

    let mut u = only_servers(vec![server("shared", "user-cmd"), server("user-only", "u")]);
    u.permissions.push(perm("p*", "allow", None));
    u.permissions.push(perm("q*", "allow", Some("agent")));
    write_section(user.path(), "mcp-servers.yaml", &u);
    write_section(user.path(), "permissions.yaml", &u);
    let mut ut = MCPConfig::new();
    ut.custom_tools.push(tool("ut", "h"));
    write_section(user.path(), "custom-tools.json", &ut);

    let mut p = only_servers(vec![server("shared", "project-cmd")]);
    p.permissions.push(perm("p*", "deny", None));
    p.permissions.push(perm("q*", "deny", Some("other")));
    write_section(project.path(), "mcp-servers.yaml", &p);
    write_section(project.path(), "permissions.yaml", &p);
    let mut pt = MCPConfig::new();
    pt.custom_tools.push(tool("pt", "h"));
    write_section(project.path(), "custom-tools.json", &pt);

    let c = MCPConfigLoader::load_with_precedence(Some(project.path()), Some(user.path())).unwrap();
    let shared = c.servers.iter().find(|s| s.id == "shared").unwrap();
    assert_eq!(shared.command, "project-cmd");
    assert_eq!(c.servers.len(), 2);
    let p_rule = c.permissions.iter().find(|r| r.pattern == "p*").unwrap();
    assert_eq!(p_rule.level, "deny");
    // same pattern with a different agent id is a distinct rule
    assert_eq!(
        c.permissions.iter().filter(|r| r.pattern == "q*").count(),
        2
    );
    let mut ids: Vec<_> = c.custom_tools.iter().map(|t| t.id.as_str()).collect();
    ids.sort();
    assert_eq!(ids, ["pt", "ut"]);

    let none = MCPConfigLoader::load_with_precedence(None, None).unwrap();
    assert!(none.servers.is_empty());
}
