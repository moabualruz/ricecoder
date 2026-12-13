//! Tool Execution and Result Handling
//!
//! Provides abstractions for executing MCP tools and handling their results,
//! including validation, error handling, and result processing.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

use async_trait::async_trait;
// Import cache types
use ricecoder_cache::{Cache, CacheBuilder, CacheConfig, CacheStorage, MemoryStorage};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{debug, error, info, warn};

use crate::{
    error::{Error, Result, ToolError},
    metadata::{ParameterMetadata, ToolMetadata},
    permissions::{MCPPermissionManager, PermissionLevelConfig},
    transport::{MCPMessage, MCPRequest, MCPResponse, MCPTransport},
};

/// Tool execution context
#[derive(Debug, Clone)]
pub struct ToolExecutionContext {
    pub tool_name: String,
    pub parameters: HashMap<String, serde_json::Value>,
    pub user_id: Option<String>,
    pub session_id: Option<String>,
    pub timeout: Duration,
    pub metadata: HashMap<String, String>,
}

/// Tool execution result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecutionResult {
    pub tool_name: String,
    pub success: bool,
    pub result: Option<serde_json::Value>,
    pub error: Option<ToolError>,
    pub execution_time_ms: u64,
    pub timestamp: SystemTime,
    pub metadata: HashMap<String, String>,
}

/// Tool executor trait
#[async_trait]
pub trait ToolExecutor: Send + Sync {
    /// Execute a tool with the given context
    async fn execute(&self, context: &ToolExecutionContext) -> Result<ToolExecutionResult>;

    /// Validate tool parameters
    async fn validate_parameters(
        &self,
        tool_name: &str,
        parameters: &HashMap<String, serde_json::Value>,
    ) -> Result<()>;

    /// Get tool metadata
    async fn get_tool_metadata(&self, tool_name: &str) -> Result<Option<ToolMetadata>>;

    /// List available tools
    async fn list_tools(&self) -> Result<Vec<ToolMetadata>>;

    /// Generate a cache key for tool execution context
    fn generate_cache_key(&self, context: &ToolExecutionContext) -> String;

    /// Check if a cached result is still valid for the current context
    fn is_cache_result_valid(
        &self,
        cached_result: &ToolExecutionResult,
        context: &ToolExecutionContext,
    ) -> bool;
}

/// MCP tool executor that communicates with MCP servers
pub struct MCPToolExecutor {
    transport: Arc<dyn MCPTransport>,
    permission_manager: Arc<MCPPermissionManager>,
    rbac_manager: Option<Arc<crate::rbac::MCRBACManager>>,
    audit_logger: Option<Arc<crate::audit::MCPAuditLogger>>,
    analytics: Option<Arc<crate::analytics::MCPAnalyticsAggregator>>,
    server_id: String,
    default_timeout: Duration,
    execution_stats: Arc<RwLock<HashMap<String, ToolExecutionStats>>>,
    result_cache: Option<Arc<Cache>>,
}

impl MCPToolExecutor {
    /// Create a new MCP tool executor
    pub fn new(
        server_id: String,
        transport: Arc<dyn MCPTransport>,
        permission_manager: Arc<MCPPermissionManager>,
    ) -> Self {
        Self {
            transport,
            permission_manager,
            rbac_manager: None,
            audit_logger: None,
            analytics: None,
            server_id,
            default_timeout: Duration::from_secs(30),
            execution_stats: Arc::new(RwLock::new(HashMap::new())),
            result_cache: None,
        }
    }

    /// Create with audit logging
    pub fn with_audit_logger(
        server_id: String,
        transport: Arc<dyn MCPTransport>,
        permission_manager: Arc<MCPPermissionManager>,
        audit_logger: Arc<crate::audit::MCPAuditLogger>,
    ) -> Self {
        Self {
            transport,
            permission_manager,
            rbac_manager: None,
            audit_logger: Some(audit_logger),
            analytics: None,
            server_id,
            default_timeout: Duration::from_secs(30),
            execution_stats: Arc::new(RwLock::new(HashMap::new())),
            result_cache: None,
        }
    }

    /// Set analytics aggregator
    pub fn with_analytics(
        mut self,
        analytics: Arc<crate::analytics::MCPAnalyticsAggregator>,
    ) -> Self {
        self.analytics = Some(analytics);
        self
    }

    /// Create with custom timeout
    pub fn with_timeout(
        server_id: String,
        transport: Arc<dyn MCPTransport>,
        permission_manager: Arc<MCPPermissionManager>,
        timeout: Duration,
    ) -> Self {
        Self {
            transport,
            permission_manager,
            rbac_manager: None,
            audit_logger: None,
            analytics: None,
            server_id,
            default_timeout: timeout,
            execution_stats: Arc::new(RwLock::new(HashMap::new())),
            result_cache: None,
        }
    }

    /// Set RBAC manager
    pub fn with_rbac_manager(mut self, rbac_manager: Arc<crate::rbac::MCRBACManager>) -> Self {
        self.rbac_manager = Some(rbac_manager);
        self
    }

    /// Enable result caching with default configuration
    pub fn with_caching(mut self) -> Self {
        let cache_config = CacheConfig {
            default_ttl: Some(Duration::from_secs(300)), // 5 minutes default TTL
            max_entries: Some(1000),                     // Max 1000 cached results
            max_size_bytes: Some(50 * 1024 * 1024),      // 50MB max cache size
            enable_metrics: true,
        };
        let cache = CacheBuilder::new()
            .config(cache_config)
            .primary_storage(Arc::new(MemoryStorage::new()))
            .build()
            .expect("Failed to create cache");
        self.result_cache = Some(Arc::new(cache));
        self
    }

    /// Enable result caching with custom cache
    pub fn with_custom_cache(mut self, cache: Arc<Cache>) -> Self {
        self.result_cache = Some(cache);
        self
    }

    /// Create with custom timeout and audit logging
    pub fn with_timeout_and_audit(
        server_id: String,
        transport: Arc<dyn MCPTransport>,
        permission_manager: Arc<MCPPermissionManager>,
        audit_logger: Arc<crate::audit::MCPAuditLogger>,
        timeout: Duration,
    ) -> Self {
        Self {
            transport,
            permission_manager,
            rbac_manager: None,
            audit_logger: Some(audit_logger),
            analytics: None,
            server_id,
            default_timeout: timeout,
            execution_stats: Arc::new(RwLock::new(HashMap::new())),
            result_cache: None,
        }
    }

    /// Update execution statistics
    async fn update_stats(&self, tool_name: &str, success: bool, execution_time_ms: u64) {
        let mut stats = self.execution_stats.write().await;
        let tool_stats = stats
            .entry(tool_name.to_string())
            .or_insert_with(|| ToolExecutionStats {
                tool_name: tool_name.to_string(),
                total_calls: 0,
                successful_calls: 0,
                failed_calls: 0,
                total_execution_time_ms: 0,
                average_execution_time_ms: 0.0,
                last_execution: None,
            });

        tool_stats.total_calls += 1;
        tool_stats.total_execution_time_ms += execution_time_ms;
        tool_stats.average_execution_time_ms =
            tool_stats.total_execution_time_ms as f64 / tool_stats.total_calls as f64;
        tool_stats.last_execution = Some(SystemTime::now());

        if success {
            tool_stats.successful_calls += 1;
        } else {
            tool_stats.failed_calls += 1;
        }
    }

    /// Get execution statistics for a tool
    pub async fn get_tool_stats(&self, tool_name: &str) -> Option<ToolExecutionStats> {
        let stats = self.execution_stats.read().await;
        stats.get(tool_name).cloned()
    }

    /// Get all execution statistics
    pub async fn get_all_stats(&self) -> HashMap<String, ToolExecutionStats> {
        let stats = self.execution_stats.read().await;
        stats.clone()
    }
}

#[async_trait]
impl ToolExecutor for MCPToolExecutor {
    async fn execute(&self, context: &ToolExecutionContext) -> Result<ToolExecutionResult> {
        let start_time = SystemTime::now();

        // Generate cache key for this tool execution
        let cache_key = self.generate_cache_key(context);

        // Check cache first if caching is enabled
        if let Some(ref cache) = self.result_cache {
            if let Ok(Some(cached_result)) = cache.get::<ToolExecutionResult>(&cache_key).await {
                // Check if cached result is still valid (not expired based on our logic)
                if self.is_cache_result_valid(&cached_result, context) {
                    debug!(
                        "Cache hit for tool '{}' with key '{}'",
                        context.tool_name, cache_key
                    );
                    return Ok(cached_result);
                } else {
                    // Remove expired cached result
                    let _ = cache.remove(&cache_key).await;
                }
            }
        }

        // Check permissions (MCP permission manager)
        let mcp_permission = self
            .permission_manager
            .check_permission(&context.tool_name, context.user_id.as_deref());

        if !matches!(
            mcp_permission,
            Ok(ricecoder_permissions::PermissionLevel::Allow)
        ) {
            let result = ToolExecutionResult {
                tool_name: context.tool_name.clone(),
                success: false,
                result: None,
                error: Some(ToolError::new(
                    context.tool_name.clone(),
                    "Permission denied".to_string(),
                    "permission_denied".to_string(),
                )),
                execution_time_ms: 0,
                timestamp: start_time,
                metadata: context.metadata.clone(),
            };

            // Audit logging for permission denial
            if let Some(ref audit_logger) = self.audit_logger {
                let _ = audit_logger
                    .log_tool_permission_check(
                        &self.server_id,
                        &context.tool_name,
                        false,
                        "Permission denied by MCP permission manager",
                        context.user_id.as_ref().map(|s| s.clone()),
                        context.session_id.as_ref().map(|s| s.clone()),
                    )
                    .await;
            }

            return Ok(result);
        }

        // Check RBAC permissions if RBAC manager is available
        if let (Some(ref rbac_manager), Some(user_id)) = (&self.rbac_manager, &context.user_id) {
            // Create a basic principal for RBAC check (in real implementation, this would be populated from user context)
            let principal = ricecoder_security::access_control::Principal {
                id: user_id.clone(),
                roles: vec![], // Would need to be populated from user context
                attributes: std::collections::HashMap::new(),
            };

            let has_rbac_permission = rbac_manager
                .check_tool_execution_permission(&principal, &context.tool_name, None)
                .unwrap_or(false);

            if !has_rbac_permission {
                let result = ToolExecutionResult {
                    tool_name: context.tool_name.clone(),
                    success: false,
                    result: None,
                    error: Some(ToolError::new(
                        context.tool_name.clone(),
                        "RBAC access denied".to_string(),
                        "rbac_denied".to_string(),
                    )),
                    execution_time_ms: 0,
                    timestamp: start_time,
                    metadata: context.metadata.clone(),
                };

                // Audit logging for RBAC denial
                if let Some(ref audit_logger) = self.audit_logger {
                    let _ = audit_logger
                        .log_tool_permission_check(
                            &self.server_id,
                            &context.tool_name,
                            false,
                            "Access denied by RBAC",
                            context.user_id.as_ref().map(|s| s.clone()),
                            context.session_id.as_ref().map(|s| s.clone()),
                        )
                        .await;
                }

                return Ok(result);
            }
        }

        // Validate parameters
        self.validate_parameters(&context.tool_name, &context.parameters)
            .await?;

        // Create MCP request
        let request_id = format!("req_{}", uuid::Uuid::new_v4().simple());
        let request = MCPRequest {
            id: request_id.clone(),
            method: format!("tools/{}", context.tool_name),
            params: serde_json::to_value(&context.parameters)
                .map_err(|e| Error::SerializationError(e))?,
        };

        let message = MCPMessage::Request(request);

        // Send request
        debug!(
            "Executing tool '{}' with parameters: {:?}",
            context.tool_name, context.parameters
        );
        self.transport.send(&message).await?;

        // Wait for response with timeout
        let timeout_result = tokio::time::timeout(context.timeout, self.transport.receive()).await;

        let execution_time_ms = start_time
            .elapsed()
            .unwrap_or(Duration::from_secs(0))
            .as_millis() as u64;

        let result = match timeout_result {
            Ok(Ok(MCPMessage::Response(response))) => {
                if response.id == request_id {
                    // Successful execution
                    let success = true;
                    self.update_stats(&context.tool_name, success, execution_time_ms)
                        .await;

                    let result = ToolExecutionResult {
                        tool_name: context.tool_name.clone(),
                        success: true,
                        result: Some(response.result),
                        error: None,
                        execution_time_ms,
                        timestamp: start_time,
                        metadata: context.metadata.clone(),
                    };

                    // Cache successful results
                    if let Some(ref cache) = self.result_cache {
                        if let Err(e) = cache.set(&cache_key, result.clone(), None).await {
                            warn!("Failed to cache tool result: {}", e);
                        } else {
                            debug!(
                                "Cached successful result for tool '{}' with key '{}'",
                                context.tool_name, cache_key
                            );
                        }
                    }

                    result
                } else {
                    // Response ID mismatch
                    let success = false;
                    self.update_stats(&context.tool_name, success, execution_time_ms)
                        .await;

                    ToolExecutionResult {
                        tool_name: context.tool_name.clone(),
                        success: false,
                        result: None,
                        error: Some(ToolError::new(
                            context.tool_name.clone(),
                            "Response ID mismatch".to_string(),
                            "execution_error".to_string(),
                        )),
                        execution_time_ms,
                        timestamp: start_time,
                        metadata: context.metadata.clone(),
                    }
                }
            }
            Ok(Ok(MCPMessage::Error(mcp_error))) => {
                // MCP error response
                let success = false;
                self.update_stats(&context.tool_name, success, execution_time_ms)
                    .await;

                let tool_error = ToolError::new(
                    context.tool_name.clone(),
                    format!(
                        "MCP error {}: {}",
                        mcp_error.error.code, mcp_error.error.message
                    ),
                    "execution_error".to_string(),
                );

                ToolExecutionResult {
                    tool_name: context.tool_name.clone(),
                    success: false,
                    result: None,
                    error: Some(tool_error),
                    execution_time_ms,
                    timestamp: start_time,
                    metadata: context.metadata.clone(),
                }
            }
            Ok(Ok(_)) => {
                // Unexpected message type
                let success = false;
                self.update_stats(&context.tool_name, success, execution_time_ms)
                    .await;

                ToolExecutionResult {
                    tool_name: context.tool_name.clone(),
                    success: false,
                    result: None,
                    error: Some(ToolError::new(
                        context.tool_name.clone(),
                        "Unexpected response type".to_string(),
                        "execution_error".to_string(),
                    )),
                    execution_time_ms,
                    timestamp: start_time,
                    metadata: context.metadata.clone(),
                }
            }
            Ok(Err(e)) => {
                // Transport error
                let success = false;
                self.update_stats(&context.tool_name, success, execution_time_ms)
                    .await;

                ToolExecutionResult {
                    tool_name: context.tool_name.clone(),
                    success: false,
                    result: None,
                    error: Some(ToolError::new(
                        context.tool_name.clone(),
                        format!("Transport error: {}", e),
                        "execution_error".to_string(),
                    )),
                    execution_time_ms,
                    timestamp: start_time,
                    metadata: context.metadata.clone(),
                }
            }
            Err(_) => {
                // Timeout
                let success = false;
                self.update_stats(&context.tool_name, success, execution_time_ms)
                    .await;

                ToolExecutionResult {
                    tool_name: context.tool_name.clone(),
                    success: false,
                    result: None,
                    error: Some(ToolError::new(
                        context.tool_name.clone(),
                        format!("Timeout after {}ms", context.timeout.as_millis()),
                        "timeout".to_string(),
                    )),
                    execution_time_ms,
                    timestamp: start_time,
                    metadata: context.metadata.clone(),
                }
            }
        };

        // Audit logging
        if let Some(ref audit_logger) = self.audit_logger {
            let _ = audit_logger
                .log_tool_execution(
                    &self.server_id,
                    &result.tool_name,
                    &result,
                    context.user_id.clone(),
                    context.session_id.clone(),
                )
                .await;
        }

        // Analytics
        if let Some(ref analytics) = self.analytics {
            let _ = analytics
                .record_tool_execution(
                    &self.server_id,
                    &result.tool_name,
                    &result,
                    context.user_id.clone(),
                    context.session_id.clone(),
                )
                .await;
        }

        Ok(result)
    }

    /// Generate a cache key for tool execution context
    fn generate_cache_key(&self, context: &ToolExecutionContext) -> String {
        use std::{
            collections::hash_map::DefaultHasher,
            hash::{Hash, Hasher},
        };

        let mut hasher = DefaultHasher::new();
        context.tool_name.hash(&mut hasher);
        serde_json::to_string(&context.parameters)
            .unwrap_or_default()
            .hash(&mut hasher);
        context.user_id.hash(&mut hasher);
        // Note: We don't include session_id in cache key as results should be consistent across sessions

        format!("tool_{}_{:x}", context.tool_name, hasher.finish())
    }

    /// Check if a cached result is still valid for the current context
    fn is_cache_result_valid(
        &self,
        cached_result: &ToolExecutionResult,
        context: &ToolExecutionContext,
    ) -> bool {
        // Basic validity checks:
        // 1. Tool name matches
        // 2. Result is not too old (we rely on cache TTL for this)
        // 3. Result was successful (we don't cache failures that might be transient)

        cached_result.tool_name == context.tool_name && cached_result.success
    }

    async fn validate_parameters(
        &self,
        tool_name: &str,
        parameters: &HashMap<String, serde_json::Value>,
    ) -> Result<()> {
        // Get tool metadata to validate parameters
        if let Some(metadata) = self.get_tool_metadata(tool_name).await? {
            for param_meta in &metadata.parameters {
                match parameters.get(&param_meta.name) {
                    Some(value) => {
                        // Basic type validation
                        if let Err(e) = self.validate_parameter_value(&param_meta, value) {
                            return Err(Error::ParameterValidationError(format!(
                                "Parameter '{}' validation failed: {}",
                                param_meta.name, e
                            )));
                        }
                    }
                    None => {
                        if param_meta.required {
                            return Err(Error::ParameterValidationError(format!(
                                "Required parameter '{}' is missing",
                                param_meta.name
                            )));
                        }
                    }
                }
            }
        }

        Ok(())
    }

    async fn get_tool_metadata(&self, tool_name: &str) -> Result<Option<ToolMetadata>> {
        // This would typically query the MCP server for tool metadata
        // For now, return None (would be implemented with actual MCP server communication)
        warn!("get_tool_metadata not fully implemented - would query MCP server");
        Ok(None)
    }

    async fn list_tools(&self) -> Result<Vec<ToolMetadata>> {
        // This would query the MCP server for available tools
        // For now, return empty list (would be implemented with actual MCP server communication)
        warn!("list_tools not fully implemented - would query MCP server");
        Ok(Vec::new())
    }
}

impl MCPToolExecutor {
    fn validate_parameter_value(
        &self,
        param_meta: &ParameterMetadata,
        value: &serde_json::Value,
    ) -> Result<()> {
        // Basic type validation based on parameter type
        match param_meta.type_.as_str() {
            "string" => {
                if !value.is_string() {
                    return Err(Error::ParameterValidationError(
                        "Expected string".to_string(),
                    ));
                }
            }
            "number" => {
                if !value.is_number() {
                    return Err(Error::ParameterValidationError(
                        "Expected number".to_string(),
                    ));
                }
            }
            "boolean" => {
                if !value.is_boolean() {
                    return Err(Error::ParameterValidationError(
                        "Expected boolean".to_string(),
                    ));
                }
            }
            "object" => {
                if !value.is_object() {
                    return Err(Error::ParameterValidationError(
                        "Expected object".to_string(),
                    ));
                }
            }
            "array" => {
                if !value.is_array() {
                    return Err(Error::ParameterValidationError(
                        "Expected array".to_string(),
                    ));
                }
            }
            _ => {
                // Unknown type, accept any value
            }
        }

        Ok(())
    }
}

/// Tool execution statistics
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecutionStats {
    pub tool_name: String,
    pub total_calls: u64,
    pub successful_calls: u64,
    pub failed_calls: u64,
    pub total_execution_time_ms: u64,
    pub average_execution_time_ms: f64,
    pub last_execution: Option<SystemTime>,
}

impl ToolExecutionStats {
    /// Calculate success rate as a percentage
    pub fn success_rate(&self) -> f64 {
        if self.total_calls == 0 {
            0.0
        } else {
            (self.successful_calls as f64 / self.total_calls as f64) * 100.0
        }
    }

    /// Get failure rate as a percentage
    pub fn failure_rate(&self) -> f64 {
        100.0 - self.success_rate()
    }
}

/// Tool result processor for handling execution results
pub struct ToolResultProcessor;

impl ToolResultProcessor {
    /// Process a tool execution result
    pub fn process_result(result: &ToolExecutionResult) -> Result<ProcessedToolResult> {
        if result.success {
            Self::process_successful_result(result)
        } else {
            Self::process_failed_result(result)
        }
    }

    fn process_successful_result(result: &ToolExecutionResult) -> Result<ProcessedToolResult> {
        // Validate result format and extract useful information
        let processed_data = if let Some(ref data) = result.result {
            Self::extract_result_data(data)?
        } else {
            ProcessedData::Empty
        };

        Ok(ProcessedToolResult {
            tool_name: result.tool_name.clone(),
            status: ExecutionStatus::Success,
            data: processed_data,
            execution_time_ms: result.execution_time_ms,
            metadata: result.metadata.clone(),
        })
    }

    fn process_failed_result(result: &ToolExecutionResult) -> Result<ProcessedToolResult> {
        let error_info = if let Some(ref error) = result.error {
            Self::categorize_error(error)
        } else {
            ErrorCategory::Unknown
        };

        Ok(ProcessedToolResult {
            tool_name: result.tool_name.clone(),
            status: ExecutionStatus::Failed(error_info),
            data: ProcessedData::Empty,
            execution_time_ms: result.execution_time_ms,
            metadata: result.metadata.clone(),
        })
    }

    fn extract_result_data(value: &serde_json::Value) -> Result<ProcessedData> {
        match value {
            serde_json::Value::String(s) => Ok(ProcessedData::Text(s.clone())),
            serde_json::Value::Number(n) => Ok(ProcessedData::Number(n.as_f64().unwrap_or(0.0))),
            serde_json::Value::Bool(b) => Ok(ProcessedData::Boolean(*b)),
            serde_json::Value::Array(arr) => Ok(ProcessedData::Array(arr.len())),
            serde_json::Value::Object(obj) => Ok(ProcessedData::Object(obj.len())),
            serde_json::Value::Null => Ok(ProcessedData::Empty),
        }
    }

    fn categorize_error(error: &ToolError) -> ErrorCategory {
        match error.error_type.as_str() {
            "permission_denied" => ErrorCategory::PermissionDenied,
            "parameter_validation" => ErrorCategory::InvalidParameters,
            "timeout" => ErrorCategory::Timeout,
            "execution_error" => ErrorCategory::ExecutionFailed,
            "not_found" => ErrorCategory::ToolNotFound,
            _ => ErrorCategory::Unknown,
        }
    }
}

/// Processed tool result
#[derive(Debug, Clone)]
pub struct ProcessedToolResult {
    pub tool_name: String,
    pub status: ExecutionStatus,
    pub data: ProcessedData,
    pub execution_time_ms: u64,
    pub metadata: HashMap<String, String>,
}

/// Execution status
#[derive(Debug, Clone)]
pub enum ExecutionStatus {
    Success,
    Failed(ErrorCategory),
}

/// Error categories
#[derive(Debug, Clone)]
pub enum ErrorCategory {
    PermissionDenied,
    InvalidParameters,
    Timeout,
    ExecutionFailed,
    ToolNotFound,
    Unknown,
}

/// Processed result data
#[derive(Debug, Clone)]
pub enum ProcessedData {
    Text(String),
    Number(f64),
    Boolean(bool),
    Array(usize),  // Length
    Object(usize), // Number of fields
    Empty,
}
