use ricecoder_mcp::{transport::MCPRequest, MCPProtocolValidator};
use serde_json::json;

/// MCP method names are namespaced with a slash (`tools/list`, `tools/call`), and this
/// crate itself sends such requests, so the validator must accept them.
#[test]
fn slash_namespaced_mcp_methods_are_valid() {
    let v = MCPProtocolValidator::new().unwrap();
    for method in ["tools/list", "tools/call", "notifications/initialized"] {
        let r = MCPRequest {
            id: "1".into(),
            method: method.into(),
            params: json!({}),
        };
        assert!(v.validate_request(&r).is_ok(), "{method} rejected");
    }
}
