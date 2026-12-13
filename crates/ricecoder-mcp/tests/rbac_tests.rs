#![allow(dead_code)]
mod common;

use std::{collections::HashMap, sync::Arc};

use common::{all_records, audit_pair};
use ricecoder_mcp::{
    error::Error,
    permissions::{MCPPermissionManager, PermissionLevelConfig, PermissionRule},
    MCPAuthorizationMiddleware, MCRBACManager,
};
use ricecoder_security::access_control::{AccessControl, Permission, Principal};
use ricecoder_security::audit::AuditEventType;

fn principal(id: &str, roles: &[&str]) -> Principal {
    Principal {
        id: id.into(),
        roles: roles.iter().map(|r| r.to_string()).collect(),
        attributes: HashMap::new(),
    }
}

fn rule(pattern: &str, level: PermissionLevelConfig) -> PermissionRule {
    PermissionRule {
        pattern: pattern.into(),
        level,
        agent_id: None,
    }
}

fn manager(rules: Vec<PermissionRule>) -> MCRBACManager {
    let mut ac = AccessControl::new();
    ac.add_custom_role("reader".into(), vec![Permission::Read]);
    ac.add_custom_role("runner".into(), vec![Permission::Execute]);
    ac.add_custom_role("writer".into(), vec![Permission::Write]);
    ac.add_custom_role("srv".into(), vec![Permission::ApiKeyAccess]);
    let mut pm = MCPPermissionManager::new();
    for r in rules {
        pm.add_global_rule(r).unwrap();
    }
    let mut m = MCRBACManager::new(Arc::new(ac), Arc::new(pm));
    m.add_role_mapping("mcp-user".into(), vec!["srv".into(), "runner".into()]);
    m
}

#[test]
fn allow_rule_still_requires_matching_rbac_permission() {
    let m = manager(vec![rule("*", PermissionLevelConfig::Allow)]);
    let runner = principal("p", &["runner"]);
    let reader = principal("q", &["reader"]);
    assert!(m
        .check_tool_execution_permission(&runner, "misc-tool", None)
        .unwrap());
    assert!(!m
        .check_tool_execution_permission(&reader, "misc-tool", None)
        .unwrap());
    // prefix based permission mapping
    assert!(m
        .check_tool_execution_permission(&reader, "read-file", None)
        .unwrap());
    assert!(!m
        .check_tool_execution_permission(&runner, "read-file", None)
        .unwrap());
    let writer = principal("w", &["writer"]);
    assert!(m
        .check_tool_execution_permission(&writer, "file-edit", None)
        .unwrap());
    assert!(!m
        .check_tool_execution_permission(&writer, "admin-x", None)
        .unwrap());
    let admin = principal("a", &["admin"]);
    assert!(m
        .check_tool_execution_permission(&admin, "admin-x", None)
        .unwrap());
    assert!(m
        .check_tool_execution_permission(&runner, "execute-cmd", None)
        .unwrap());
}

#[test]
fn ask_requires_rbac_and_deny_always_blocks() {
    let m = manager(vec![
        rule("ask-*", PermissionLevelConfig::Ask),
        rule("deny-*", PermissionLevelConfig::Deny),
    ]);
    let admin = principal("a", &["admin"]);
    let nobody = principal("n", &[]);
    assert!(m
        .check_tool_execution_permission(&admin, "ask-it", None)
        .unwrap());
    assert!(!m
        .check_tool_execution_permission(&nobody, "ask-it", None)
        .unwrap());
    assert!(!m
        .check_tool_execution_permission(&admin, "deny-it", None)
        .unwrap());
    // unmatched tool defaults to deny
    assert!(!m
        .check_tool_execution_permission(&admin, "other", None)
        .unwrap());
}

#[test]
fn agent_rule_overrides_global_rule() {
    let mut ac = AccessControl::new();
    ac.add_custom_role("runner".into(), vec![Permission::Execute]);
    let mut pm = MCPPermissionManager::new();
    pm.add_global_rule(rule("*", PermissionLevelConfig::Deny))
        .unwrap();
    pm.add_agent_rule("agent-1".into(), rule("*", PermissionLevelConfig::Allow))
        .unwrap();
    let m = MCRBACManager::new(Arc::new(ac), Arc::new(pm));
    let p = principal("p", &["runner"]);
    assert!(m
        .check_tool_execution_permission(&p, "t", Some("agent-1"))
        .unwrap());
    assert!(!m
        .check_tool_execution_permission(&p, "t", Some("agent-2"))
        .unwrap());
    assert!(!m.check_tool_execution_permission(&p, "t", None).unwrap());
}

#[test]
fn server_access_uses_role_mapping() {
    let m = manager(vec![]);
    assert!(m
        .check_server_access(&principal("p", &["mcp-user"]), "s")
        .unwrap());
    assert!(m
        .check_server_access(&principal("p", &["srv"]), "s")
        .unwrap());
    assert!(!m
        .check_server_access(&principal("p", &["reader"]), "s")
        .unwrap());
    assert!(!m
        .check_server_access(&principal("p", &["unknown"]), "s")
        .unwrap());
}

#[test]
fn principal_permissions_listing() {
    let m = manager(vec![]);
    assert!(m
        .get_principal_mcp_permissions(&principal("p", &[]))
        .is_empty());
    let perms = m.get_principal_mcp_permissions(&principal("p", &["admin"]));
    for expected in [
        "mcp:server:access",
        "mcp:tool:file:execute",
        "mcp:tool:read:execute",
        "mcp:tool:execute:execute",
        "mcp:tool:admin:execute",
    ] {
        assert!(perms.contains(&expected.to_string()), "missing {expected}");
    }
    let perms = m.get_principal_mcp_permissions(&principal("p", &["reader"]));
    assert_eq!(perms, vec!["mcp:tool:read:execute".to_string()]);
}

#[tokio::test]
async fn middleware_authorizes_and_audits_both_outcomes() {
    let (logger, storage) = audit_pair();
    let mw = MCPAuthorizationMiddleware::new(
        Arc::new(manager(vec![rule("*", PermissionLevelConfig::Allow)])),
        logger,
    );
    mw.authorize_server_access(&principal("p", &["srv"]), "s1")
        .await
        .unwrap();
    let err = mw
        .authorize_server_access(&principal("q", &[]), "s1")
        .await
        .unwrap_err();
    assert!(matches!(err, Error::AuthorizationError(m) if m.contains("s1")));
    mw.authorize_tool_execution(&principal("p", &["runner"]), "t", None)
        .await
        .unwrap();
    let err = mw
        .authorize_tool_execution(&principal("q", &["reader"]), "t", None)
        .await
        .unwrap_err();
    assert!(matches!(err, Error::AuthorizationError(m) if m.contains("execute tool t")));

    let recs = all_records(&storage).await;
    assert_eq!(recs.len(), 4);
    assert_eq!(recs[0].resource, "mcp:server:s1");
    assert_eq!(recs[0].action, "access");
    assert!(matches!(recs[0].event_type, AuditEventType::Authorization));
    assert!(matches!(
        recs[1].event_type,
        AuditEventType::SecurityViolation
    ));
    assert_eq!(recs[1].metadata["reason"], "RBAC check failed");
    assert_eq!(recs[2].resource, "mcp:tool:t");
    assert_eq!(recs[2].action, "execute");
    assert_eq!(recs[3].metadata["allowed"], false);
    assert_eq!(recs[3].metadata["rbac_check"], true);
}
