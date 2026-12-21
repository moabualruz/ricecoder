//! External Tool Integration for RiceCoder Agents
//!
//! This module provides application layer integration for external tool execution,
//! allowing agents to execute tools through various backends including MCP servers,
//! external APIs, and custom implementations.

use std::{collections::HashMap, sync::Arc};

#[cfg(feature = "mcp")]
use rmcp::transport::TokioChildProcess;
#[cfg(feature = "mcp")]
use rmcp::{
    model::{CallToolRequestParams, CallToolResult, ContentBlock},
    service::{RoleClient, RunningService},
    ServiceExt,
};
use serde_json::json;
use tokio::sync::RwLock;
use tracing::{debug, error, info, warn};

use crate::{
    error::AgentError,
    tool_invokers::{ExtensibleToolInvoker, ToolBackend},
    tool_registry::ToolInvoker,
};

/// External Tool Backend
///
/// Generic backend for executing external tools through various protocols
/// including MCP, HTTP APIs, and custom implementations.
#[derive(Clone)]
pub struct ExternalToolBackend {
    backend_type: String,
    executor: Arc<dyn ToolExecutor + Send + Sync>,
}

impl ExternalToolBackend {
    /// Create a new external tool backend
    pub fn new(backend_type: String, executor: Arc<dyn ToolExecutor + Send + Sync>) -> Self {
        Self {
            backend_type,
            executor,
        }
    }

    /// Create an MCP backend
    #[cfg(feature = "mcp")]
    pub fn mcp(server_command: String, server_args: Vec<String>) -> Self {
        Self::new(
            "mcp".to_string(),
            Arc::new(MCPToolExecutor::new(server_command, server_args)),
        )
    }

    /// Create an MCP backend with default settings (placeholder)
    pub fn mcp_default() -> Self {
        Self::new("mcp".to_string(), Arc::new(MockToolExecutor::new()))
    }

    /// Create an HTTP API backend
    pub fn http_api(base_url: String) -> Self {
        Self::new(
            "http_api".to_string(),
            Arc::new(HTTPToolExecutor::new(base_url)),
        )
    }
}

#[async_trait::async_trait]
impl ToolBackend for ExternalToolBackend {
    async fn invoke_tool(&self, input: serde_json::Value) -> Result<serde_json::Value, String> {
        debug!(backend_type = %self.backend_type, "Invoking external tool");

        // Extract tool name and parameters
        let tool_name = input
            .get("tool_name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Missing 'tool_name' field in input".to_string())?;

        let parameters = input
            .get("parameters")
            .cloned()
            .unwrap_or_else(|| json!({}));

        let backend_config = input
            .get("backend_config")
            .cloned()
            .unwrap_or_else(|| json!({}));

        info!(tool_name = %tool_name, backend_type = %self.backend_type, "Executing external tool");

        // Execute through the backend executor
        let result = self
            .executor
            .execute_tool(tool_name, parameters, backend_config)
            .await?;

        Ok(json!({
            "success": result.success,
            "result": result.data,
            "error": result.error,
            "execution_time_ms": result.execution_time_ms,
            "metadata": {
                "provider": "external",
                "backend": self.backend_type,
                "tool_name": tool_name
            }
        }))
    }

    fn backend_metadata(&self) -> serde_json::Value {
        json!({
            "backend_type": self.backend_type,
            "capabilities": ["tool_execution"],
            "executor_type": std::any::type_name::<dyn ToolExecutor>()
        })
    }
}

/// Tool execution result
pub struct ToolExecutionResult {
    /// Whether the tool call succeeded
    pub success: bool,
    /// Tool output payload, if any
    pub data: Option<serde_json::Value>,
    /// Error message when the call failed
    pub error: Option<String>,
    /// Wall-clock execution time in milliseconds
    pub execution_time_ms: u64,
}

/// Tool executor trait for external tool execution
#[async_trait::async_trait]
pub trait ToolExecutor: Send + Sync {
    /// Execute a tool with the given parameters
    async fn execute_tool(
        &self,
        tool_name: &str,
        parameters: serde_json::Value,
        config: serde_json::Value,
    ) -> Result<ToolExecutionResult, String>;
}

/// Mock tool executor for development and testing
pub struct MockToolExecutor;

impl MockToolExecutor {
    /// Create a mock executor
    pub fn new() -> Self {
        Self
    }
}

impl Default for MockToolExecutor {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl ToolExecutor for MockToolExecutor {
    async fn execute_tool(
        &self,
        tool_name: &str,
        _parameters: serde_json::Value,
        _config: serde_json::Value,
    ) -> Result<ToolExecutionResult, String> {
        // Mock implementation - return success for any tool
        Ok(ToolExecutionResult {
            success: true,
            data: Some(json!({
                "tool_executed": tool_name,
                "mock_result": true
            })),
            error: None,
            execution_time_ms: 100,
        })
    }
}

/// HTTP API tool executor
pub struct HTTPToolExecutor {
    base_url: String,
    client: reqwest::Client,
}

impl HTTPToolExecutor {
    /// Create an executor that calls tools over HTTP at `base_url`
    pub fn new(base_url: String) -> Self {
        Self {
            base_url,
            client: reqwest::Client::new(),
        }
    }
}

#[async_trait::async_trait]
impl ToolExecutor for HTTPToolExecutor {
    async fn execute_tool(
        &self,
        tool_name: &str,
        parameters: serde_json::Value,
        _config: serde_json::Value,
    ) -> Result<ToolExecutionResult, String> {
        let start_time = std::time::Instant::now();

        // Construct API endpoint
        let endpoint = format!(
            "{}/tools/{}",
            self.base_url.trim_end_matches('/'),
            tool_name
        );

        // Make HTTP request
        let response = self
            .client
            .post(&endpoint)
            .json(&parameters)
            .send()
            .await
            .map_err(|e| format!("HTTP request failed: {}", e))?;

        let execution_time = start_time.elapsed().as_millis() as u64;

        if response.status().is_success() {
            let result: serde_json::Value = response
                .json()
                .await
                .map_err(|e| format!("Failed to parse response: {}", e))?;

            Ok(ToolExecutionResult {
                success: true,
                data: Some(result),
                error: None,
                execution_time_ms: execution_time,
            })
        } else {
            let error_text = response
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());

            Ok(ToolExecutionResult {
                success: false,
                data: None,
                error: Some(error_text),
                execution_time_ms: execution_time,
            })
        }
    }
}

/// MCP (Model Context Protocol) tool executor
#[cfg(feature = "mcp")]
pub struct MCPToolExecutor {
    client: Arc<RwLock<Option<RunningService<RoleClient, ()>>>>,
    server_command: String,
    server_args: Vec<String>,
}

#[cfg(feature = "mcp")]
impl MCPToolExecutor {
    /// Create a new MCP tool executor
    pub fn new(server_command: String, server_args: Vec<String>) -> Self {
        Self {
            client: Arc::new(RwLock::new(None)),
            server_command,
            server_args,
        }
    }

    /// Ensure MCP client is initialized
    async fn ensure_client(&self) -> Result<(), String> {
        let mut client_guard = self.client.write().await;

        if client_guard.is_none() {
            debug!(
                command = %self.server_command,
                args = ?self.server_args,
                "Initializing MCP client"
            );

            let mut command = tokio::process::Command::new(&self.server_command);
            command.args(&self.server_args);
            let transport = TokioChildProcess::new(command)
                .map_err(|e| format!("Failed to create MCP transport: {}", e))?;
            let client = ()
                .serve(transport)
                .await
                .map_err(|e| format!("Failed to initialize MCP client: {}", e))?;

            *client_guard = Some(client);

            info!("MCP client initialized successfully");
        }

        Ok(())
    }
}

#[cfg(feature = "mcp")]
#[async_trait::async_trait]
impl ToolExecutor for MCPToolExecutor {
    async fn execute_tool(
        &self,
        tool_name: &str,
        parameters: serde_json::Value,
        _config: serde_json::Value,
    ) -> Result<ToolExecutionResult, String> {
        let arguments = parameters
            .as_object()
            .cloned()
            .ok_or_else(|| "MCP tool parameters must be a JSON object".to_string())?;
        let start_time = std::time::Instant::now();

        // Ensure client is initialized
        self.ensure_client().await?;

        let client_guard = self.client.read().await;
        let client = client_guard
            .as_ref()
            .ok_or_else(|| "MCP client not initialized".to_string())?;

        debug!(tool_name = %tool_name, "Executing tool via MCP");

        let result = client
            .call_tool(CallToolRequestParams::new(tool_name.to_owned()).with_arguments(arguments))
            .await
            .map_err(|e| format!("MCP tool execution failed: {}", e))?;

        let execution_time = start_time.elapsed().as_millis() as u64;
        Ok(convert_mcp_result(result, execution_time))
    }
}

#[cfg(feature = "mcp")]
fn convert_mcp_result(result: CallToolResult, execution_time_ms: u64) -> ToolExecutionResult {
    if result.is_error.unwrap_or(false) {
        let error = result
            .content
            .iter()
            .find_map(|content| match content {
                ContentBlock::Text(text) => Some(text.text.clone()),
                _ => None,
            })
            .unwrap_or_else(|| "MCP tool returned an error".to_string());

        return ToolExecutionResult {
            success: false,
            data: None,
            error: Some(error),
            execution_time_ms,
        };
    }

    let data = result.structured_content.or_else(|| {
        Some(match result.content.first() {
            Some(content) => match content {
                ContentBlock::Text(text) => json!(text.text),
                ContentBlock::Image(_) => {
                    json!({"type": "image", "content": "Image content not supported"})
                }
                ContentBlock::Resource(_) => {
                    json!({"type": "resource", "content": "Resource content not supported"})
                }
                ContentBlock::Audio(_) => {
                    json!({"type": "audio", "content": "Audio content not supported"})
                }
                ContentBlock::ResourceLink(_) => json!({
                    "type": "resource_link",
                    "content": "Resource link content not supported"
                }),
                _ => json!({"type": "unknown", "content": "Content type not supported"}),
            },
            None => json!({"content": []}),
        })
    });

    ToolExecutionResult {
        success: true,
        data,
        error: None,
        execution_time_ms,
    }
}

/// MCP Security Configuration
#[derive(Clone, Debug)]
pub struct McpSecurityConfig {
    /// Whether to require authentication for MCP operations
    pub require_authentication: bool,
    /// Allowed server commands (whitelist)
    pub allowed_commands: Vec<String>,
    /// Tool execution permissions
    pub tool_permissions: HashMap<String, ToolPermission>,
    /// Audit logging enabled
    pub audit_logging: bool,
    /// Maximum execution time per tool (seconds)
    pub max_execution_time_secs: u64,
    /// Rate limiting configuration
    pub rate_limit: Option<RateLimitConfig>,
}

/// Tool permission configuration
#[derive(Clone, Debug)]
pub struct ToolPermission {
    /// Whether the tool is allowed to execute
    pub allowed: bool,
    /// Required authentication level
    pub auth_level: AuthLevel,
    /// Parameter validation rules
    pub parameter_validation: ParameterValidation,
}

/// Authentication level required
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthLevel {
    /// No authentication required
    None,
    /// Basic authentication
    Basic,
    /// Session-based authentication
    Session,
    /// Admin-level authentication
    Admin,
}

/// Parameter validation rules
#[derive(Clone, Debug)]
pub struct ParameterValidation {
    /// Maximum parameter size (bytes)
    pub max_size: usize,
    /// Allowed parameter types
    pub allowed_types: Vec<String>,
    /// Custom validation rules
    pub custom_rules: Vec<String>,
}

/// Rate limiting configuration
#[derive(Clone, Debug)]
pub struct RateLimitConfig {
    /// Maximum requests per minute
    pub requests_per_minute: u32,
    /// Maximum concurrent executions
    pub max_concurrent: u32,
}

/// External Tool Integration Service
///
/// Application service that manages external tool execution backends
/// for agents. This provides the clean architecture application layer interface
/// for tool integration without tight coupling to specific protocols.
pub struct ExternalToolIntegrationService {
    tool_invoker: ExtensibleToolInvoker,
    configured_backends: RwLock<Vec<String>>,
    security_config: McpSecurityConfig,
    audit_log: RwLock<Vec<AuditEntry>>,
}

/// Audit log entry for MCP operations
#[derive(Clone, Debug)]
pub struct AuditEntry {
    /// Unix timestamp in seconds
    pub timestamp: u64,
    /// Operation name
    pub operation: String,
    /// MCP server name
    pub server: String,
    /// Tool name, if the operation targeted a tool
    pub tool: Option<String>,
    /// Acting user, if known
    pub user: Option<String>,
    /// Session identifier, if any
    pub session_id: Option<String>,
    /// Whether the operation succeeded
    pub success: bool,
    /// Error message when the operation failed
    pub error_message: Option<String>,
    /// Execution time in milliseconds, if measured
    pub execution_time_ms: Option<u64>,
}

impl ExternalToolIntegrationService {
    /// Create a new external tool integration service
    pub fn new() -> Self {
        Self {
            tool_invoker: ExtensibleToolInvoker::new(),
            configured_backends: RwLock::new(Vec::new()),
            security_config: McpSecurityConfig::default(),
            audit_log: RwLock::new(Vec::new()),
        }
    }

    /// Check if the operation is allowed based on security configuration
    async fn check_security(
        &self,
        server: &str,
        tool: &str,
        session_id: Option<&str>,
    ) -> Result<(), AgentError> {
        // Check if authentication is required
        if self.security_config.require_authentication && session_id.is_none() {
            self.log_audit(
                "authentication_required",
                server,
                Some(tool),
                session_id,
                false,
                Some("Authentication required".to_string()),
                None,
            )
            .await;
            return Err(AgentError::AuthenticationRequired);
        }

        // Check tool permissions
        if let Some(permission) = self.security_config.tool_permissions.get(tool) {
            if !permission.allowed {
                self.log_audit(
                    "tool_not_allowed",
                    server,
                    Some(tool),
                    session_id,
                    false,
                    Some("Tool execution not allowed".to_string()),
                    None,
                )
                .await;
                return Err(AgentError::PermissionDenied(
                    "Tool execution not allowed".to_string(),
                ));
            }

            // Check authentication level
            match permission.auth_level {
                AuthLevel::None => {}
                AuthLevel::Basic | AuthLevel::Session => {
                    if session_id.is_none() {
                        self.log_audit(
                            "insufficient_auth",
                            server,
                            Some(tool),
                            session_id,
                            false,
                            Some("Insufficient authentication level".to_string()),
                            None,
                        )
                        .await;
                        return Err(AgentError::AuthenticationRequired);
                    }
                }
                AuthLevel::Admin => {
                    // TODO: Check admin privileges
                    self.log_audit(
                        "admin_required",
                        server,
                        Some(tool),
                        session_id,
                        false,
                        Some("Admin privileges required".to_string()),
                        None,
                    )
                    .await;
                    return Err(AgentError::PermissionDenied(
                        "Admin privileges required".to_string(),
                    ));
                }
            }
        }

        Ok(())
    }

    /// Validate tool parameters against security rules
    fn validate_parameters(
        &self,
        tool: &str,
        parameters: &serde_json::Value,
    ) -> Result<(), AgentError> {
        if let Some(permission) = self.security_config.tool_permissions.get(tool) {
            let param_size = serde_json::to_string(parameters)
                .map(|s| s.len())
                .unwrap_or(0);

            if param_size > permission.parameter_validation.max_size {
                return Err(AgentError::ValidationError(format!(
                    "Parameter size {} exceeds maximum allowed size {}",
                    param_size, permission.parameter_validation.max_size
                )));
            }

            // Validate parameter types
            self.validate_parameter_types(
                parameters,
                &permission.parameter_validation.allowed_types,
            )?;
        }

        Ok(())
    }

    /// Validate parameter types recursively
    fn validate_parameter_types(
        &self,
        value: &serde_json::Value,
        allowed_types: &[String],
    ) -> Result<(), AgentError> {
        let value_type = match value {
            serde_json::Value::Null => "null",
            serde_json::Value::Bool(_) => "boolean",
            serde_json::Value::Number(_) => "number",
            serde_json::Value::String(_) => "string",
            serde_json::Value::Array(_) => "array",
            serde_json::Value::Object(_) => "object",
        };

        if !allowed_types.contains(&value_type.to_string()) {
            return Err(AgentError::ValidationError(format!(
                "Parameter type '{}' is not allowed. Allowed types: {:?}",
                value_type, allowed_types
            )));
        }

        // Recursively validate nested structures
        match value {
            serde_json::Value::Array(arr) => {
                for item in arr {
                    self.validate_parameter_types(item, allowed_types)?;
                }
            }
            serde_json::Value::Object(obj) => {
                for (_, val) in obj {
                    self.validate_parameter_types(val, allowed_types)?;
                }
            }
            _ => {}
        }

        Ok(())
    }

    /// Log audit entry
    #[allow(clippy::too_many_arguments)] // private helper taking one argument per AuditEntry field
    async fn log_audit(
        &self,
        operation: &str,
        server: &str,
        tool: Option<&str>,
        session_id: Option<&str>,
        success: bool,
        error_message: Option<String>,
        execution_time_ms: Option<u64>,
    ) {
        if !self.security_config.audit_logging {
            return;
        }

        let entry = AuditEntry {
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            operation: operation.to_string(),
            server: server.to_string(),
            tool: tool.map(|s| s.to_string()),
            user: None, // TODO: Add user context
            session_id: session_id.map(|s| s.to_string()),
            success,
            error_message,
            execution_time_ms,
        };

        let mut audit_log = self.audit_log.write().await;
        audit_log.push(entry);

        // Keep only last 1000 entries
        if audit_log.len() > 1000 {
            audit_log.drain(0..100);
        }
    }

    /// Get audit log
    pub async fn get_audit_log(&self) -> Vec<AuditEntry> {
        self.audit_log.read().await.clone()
    }

    /// Update security configuration
    pub fn update_security_config(&mut self, config: McpSecurityConfig) {
        self.security_config = config;
    }

    /// Get current security configuration
    pub fn get_security_config(&self) -> &McpSecurityConfig {
        &self.security_config
    }

    /// Check if tool integration is ready
    pub async fn is_ready(&self) -> bool {
        self.tool_invoker.has_backend().await
    }

    /// Execute a tool
    pub async fn execute_tool(
        &self,
        tool_name: &str,
        parameters: serde_json::Value,
        session_id: Option<String>,
    ) -> Result<serde_json::Value, AgentError> {
        let start_time = std::time::Instant::now();

        if !self.tool_invoker.has_backend().await {
            self.log_audit(
                "no_backend",
                "unknown",
                Some(tool_name),
                session_id.as_deref(),
                false,
                Some("No tool backend configured".to_string()),
                None,
            )
            .await;
            return Err(AgentError::ExecutionFailed(
                "No tool backend configured".to_string(),
            ));
        }

        // Security checks
        self.check_security("unknown", tool_name, session_id.as_deref())
            .await?;

        // Validate input parameters against security rules
        self.validate_parameters(tool_name, &parameters)?;

        let input = json!({
            "tool_name": tool_name,
            "parameters": parameters,
            "backend_config": {
                "session_id": session_id,
                "timeout_seconds": self.security_config.max_execution_time_secs
            }
        });

        // Execute with retry logic
        let result = self.execute_with_retry(tool_name, input).await;

        let execution_time = start_time.elapsed().as_millis() as u64;

        // Log audit entry
        let success = result.is_ok();
        let error_msg = result.as_ref().err().map(|e| e.to_string());
        self.log_audit(
            "tool_execution",
            "unknown",
            Some(tool_name),
            session_id.as_deref(),
            success,
            error_msg,
            Some(execution_time),
        )
        .await;

        result
    }

    /// Configure a backend
    pub async fn configure_backend(
        &self,
        name: String,
        backend: ExternalToolBackend,
    ) -> Result<(), AgentError> {
        // Configure the backend in the tool invoker
        self.tool_invoker
            .configure_backend(backend)
            .await
            .map_err(|e| {
                AgentError::ExecutionFailed(format!(
                    "Failed to configure backend '{}': {}",
                    name, e
                ))
            })?;

        // Track configured backends
        let mut configured = self.configured_backends.write().await;
        if !configured.contains(&name) {
            configured.push(name.clone());
        }

        Ok(())
    }

    /// Get list of configured backends
    pub async fn get_configured_backends(&self) -> Vec<String> {
        self.configured_backends.read().await.clone()
    }

    /// Execute tool with retry logic and error classification
    async fn execute_with_retry(
        &self,
        tool_name: &str,
        input: serde_json::Value,
    ) -> Result<serde_json::Value, AgentError> {
        let max_retries = 3;
        let mut last_error = None;

        for attempt in 1..=max_retries {
            debug!(
                tool_name = %tool_name,
                attempt = attempt,
                max_retries = max_retries,
                "Attempting tool execution"
            );

            // Execute with timeout
            let execution_result = tokio::time::timeout(
                std::time::Duration::from_secs(30),
                self.tool_invoker.invoke(input.clone()),
            )
            .await;

            match execution_result {
                Ok(Ok(result)) => {
                    // Check if the result indicates success
                    if result.get("success") == Some(&json!(true)) {
                        if attempt > 1 {
                            info!(
                                tool_name = %tool_name,
                                attempt = attempt,
                                "Tool execution succeeded after retry"
                            );
                        }
                        return Ok(result);
                    } else {
                        // Tool returned error result
                        let error_msg = result
                            .get("error")
                            .and_then(|e| e.as_str())
                            .unwrap_or("Unknown tool error");

                        // Classify error to determine if retry is appropriate
                        if self.should_retry_error(error_msg) && attempt < max_retries {
                            warn!(
                                tool_name = %tool_name,
                                attempt = attempt,
                                error = %error_msg,
                                "Retrying tool execution due to transient error"
                            );
                            last_error = Some(AgentError::ExecutionFailed(error_msg.to_string()));
                            tokio::time::sleep(std::time::Duration::from_millis(
                                500 * attempt as u64,
                            ))
                            .await;
                            continue;
                        } else {
                            return Err(AgentError::ExecutionFailed(error_msg.to_string()));
                        }
                    }
                }
                Ok(Err(e)) => {
                    // Tool invoker error
                    if self.should_retry_error(&e) && attempt < max_retries {
                        warn!(
                            tool_name = %tool_name,
                            attempt = attempt,
                            error = %e,
                            "Retrying tool execution due to invoker error"
                        );
                        last_error = Some(AgentError::ExecutionFailed(e));
                        tokio::time::sleep(std::time::Duration::from_millis(500 * attempt as u64))
                            .await;
                        continue;
                    } else {
                        return Err(AgentError::ExecutionFailed(e));
                    }
                }
                Err(_) => {
                    // Timeout
                    if attempt < max_retries {
                        warn!(
                            tool_name = %tool_name,
                            attempt = attempt,
                            "Tool execution timed out, retrying"
                        );
                        last_error = Some(AgentError::Timeout(30000));
                        tokio::time::sleep(std::time::Duration::from_millis(1000 * attempt as u64))
                            .await;
                        continue;
                    } else {
                        return Err(AgentError::Timeout(30000));
                    }
                }
            }
        }

        // All retries exhausted
        error!(
            tool_name = %tool_name,
            max_retries = max_retries,
            "Tool execution failed after all retries"
        );
        Err(last_error.unwrap_or_else(|| {
            AgentError::ExecutionFailed("Unknown error after retries".to_string())
        }))
    }

    /// Determine if an error should trigger a retry
    fn should_retry_error(&self, error_msg: &str) -> bool {
        let error_lower = error_msg.to_lowercase();

        // Retry on transient errors
        error_lower.contains("timeout")
            || error_lower.contains("connection refused")
            || error_lower.contains("connection reset")
            || error_lower.contains("temporary failure")
            || error_lower.contains("server unavailable")
            || error_lower.contains("rate limit")
            || error_lower.contains("too many requests")
    }
}

impl Default for McpSecurityConfig {
    fn default() -> Self {
        Self {
            require_authentication: false,
            allowed_commands: Vec::new(), // Empty means allow all
            tool_permissions: HashMap::new(),
            audit_logging: true,
            max_execution_time_secs: 300, // 5 minutes
            rate_limit: Some(RateLimitConfig {
                requests_per_minute: 60,
                max_concurrent: 5,
            }),
        }
    }
}

impl Default for ExternalToolIntegrationService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(test, feature = "mcp"))]
mod mcp_result_tests {
    use super::*;
    use rmcp::model::{CallToolResult, ContentBlock};

    #[test]
    fn maps_structured_mcp_success() {
        let output = convert_mcp_result(CallToolResult::structured(json!({"answer": 42})), 7);

        assert!(output.success);
        assert_eq!(output.data, Some(json!({"answer": 42})));
        assert_eq!(output.error, None);
        assert_eq!(output.execution_time_ms, 7);
    }

    #[test]
    fn maps_text_mcp_success() {
        let output = convert_mcp_result(
            CallToolResult::success(vec![ContentBlock::text("tool output")]),
            9,
        );

        assert!(output.success);
        assert_eq!(output.data, Some(json!("tool output")));
        assert_eq!(output.error, None);
        assert_eq!(output.execution_time_ms, 9);
    }

    #[test]
    fn preserves_mcp_tool_error_message() {
        let output = convert_mcp_result(
            CallToolResult::error(vec![ContentBlock::text("permission denied")]),
            13,
        );

        assert!(!output.success);
        assert_eq!(output.data, None);
        assert_eq!(output.error.as_deref(), Some("permission denied"));
        assert_eq!(output.execution_time_ms, 13);
    }

    #[tokio::test]
    async fn rejects_non_object_arguments_before_starting_the_server() {
        let executor = MCPToolExecutor::new("missing-mcp-server".to_string(), Vec::new());
        let error = match executor.execute_tool("tool", json!(42), json!({})).await {
            Ok(_) => panic!("non-object MCP arguments must be rejected"),
            Err(error) => error,
        };

        assert_eq!(error, "MCP tool parameters must be a JSON object");
    }
}
