use ricecoder_mcp::error::{Error, ErrorContext, ErrorLogEntry, ToolCall, ToolError, ToolResult};

fn all_variants() -> Vec<(Error, &'static str, &'static str)> {
    let s = || "x".to_string();
    vec![
        (
            Error::ServerError(s()),
            "ServerError",
            "MCP server error: x",
        ),
        (
            Error::ConfigError(s()),
            "ConfigError",
            "check your configuration",
        ),
        (
            Error::ValidationError(s()),
            "ValidationError",
            "Validation error: x",
        ),
        (
            Error::TimeoutError(7),
            "TimeoutError",
            "timed out after 7ms",
        ),
        (
            Error::ToolNotFound(s()),
            "ToolNotFound",
            "Tool 'x' not found",
        ),
        (
            Error::PermissionDenied(s()),
            "PermissionDenied",
            "Permission denied for tool 'x'",
        ),
        (
            Error::ExecutionError(s()),
            "ExecutionError",
            "Tool execution failed: x",
        ),
        (
            Error::ParameterValidationError(s()),
            "ParameterValidationError",
            "Invalid tool parameters: x",
        ),
        (
            Error::OutputValidationError(s()),
            "OutputValidationError",
            "invalid output: x",
        ),
        (
            Error::NamingConflict(s()),
            "NamingConflict",
            "qualified tool name",
        ),
        (
            Error::ConnectionError(s()),
            "ConnectionError",
            "network connection",
        ),
        (
            Error::SerializationError(serde_json::from_str::<u8>("x").unwrap_err()),
            "SerializationError",
            "data format",
        ),
        (
            Error::StorageError(s()),
            "StorageError",
            "storage configuration",
        ),
        (
            Error::IoError(std::io::Error::new(std::io::ErrorKind::Other, "disk")),
            "IoError",
            "file permissions",
        ),
        (
            Error::InternalError(s()),
            "InternalError",
            "contact support",
        ),
        (
            Error::ServerDisconnected(s()),
            "ServerDisconnected",
            "Server 'x' disconnected",
        ),
        (
            Error::ReconnectionFailed(s()),
            "ReconnectionFailed",
            "Failed to reconnect",
        ),
        (
            Error::MaxRetriesExceeded(s()),
            "MaxRetriesExceeded",
            "Maximum reconnection attempts",
        ),
        (
            Error::ExecutionInterrupted,
            "ExecutionInterrupted",
            "interrupted",
        ),
        (
            Error::InvalidToolParameters(s()),
            "InvalidToolParameters",
            "Invalid tool parameters: x",
        ),
        (
            Error::InvalidToolOutput(s()),
            "InvalidToolOutput",
            "invalid output: x",
        ),
        (
            Error::ConfigValidationError(s()),
            "ConfigValidationError",
            "fix your configuration",
        ),
        (
            Error::ToolRegistrationError(s()),
            "ToolRegistrationError",
            "tool definition",
        ),
        (
            Error::MultipleNamingConflicts(s()),
            "MultipleNamingConflicts",
            "qualified tool names",
        ),
        (
            Error::ServerNotFound(s()),
            "ServerNotFound",
            "Server 'x' not found",
        ),
        (
            Error::AuthorizationError(s()),
            "AuthorizationError",
            "check your permissions",
        ),
    ]
}

#[test]
fn every_variant_has_a_type_name_and_actionable_user_message() {
    for (err, ty, needle) in all_variants() {
        assert_eq!(err.error_type(), ty);
        assert!(
            err.user_message().contains(needle),
            "{ty}: {}",
            err.user_message()
        );
        assert!(!err.to_string().is_empty());
    }
}

#[test]
fn recoverable_and_permanent_classification_is_disjoint() {
    for (err, ty, _) in all_variants() {
        let recoverable = matches!(
            ty,
            "TimeoutError" | "ConnectionError" | "ServerDisconnected" | "ExecutionInterrupted"
        );
        let permanent = matches!(
            ty,
            "ToolNotFound" | "PermissionDenied" | "NamingConflict" | "MultipleNamingConflicts"
        );
        assert_eq!(err.is_recoverable(), recoverable, "{ty}");
        assert_eq!(err.is_permanent(), permanent, "{ty}");
    }
}

#[test]
fn conversions_from_io_json_and_security_errors() {
    let io: Error = std::io::Error::new(std::io::ErrorKind::NotFound, "nf").into();
    assert!(matches!(io, Error::IoError(_)));
    let js: Error = serde_json::from_str::<u8>("").unwrap_err().into();
    assert!(matches!(js, Error::SerializationError(_)));
    let sec: Error = ricecoder_security::SecurityError::Validation {
        message: "bad".into(),
    }
    .into();
    assert!(matches!(&sec, Error::AuthorizationError(m) if m.contains("bad")));
}

#[test]
fn error_context_builds_and_displays_set_fields_only() {
    let empty = ErrorContext::default();
    assert_eq!(empty.to_string(), "ErrorContext { }");
    let c = ErrorContext::new()
        .with_tool_id("t".into())
        .with_parameters("p=1".into())
        .with_server_id("s".into())
        .with_stack_trace("trace".into());
    assert_eq!(
        c.to_string(),
        "ErrorContext { tool_id: t parameters: p=1 server_id: s stack_trace: trace }"
    );
    assert_eq!(c.clone().stack_trace.as_deref(), Some("trace"));
}

#[test]
fn tool_error_context_is_omitted_from_json_when_absent() {
    let plain = ToolError::new("t".into(), "e".into(), "k".into());
    let v = serde_json::to_value(&plain).unwrap();
    assert!(v.get("context").is_none());
    let with = plain.with_context("why".into());
    let v = serde_json::to_value(&with).unwrap();
    assert_eq!(v["context"], "why");
    let back: ToolError = serde_json::from_value(v).unwrap();
    assert_eq!(back.context.as_deref(), Some("why"));
}

#[test]
fn log_entry_builders_populate_every_field() {
    let e = ErrorLogEntry::new("K".into(), "msg".into())
        .with_tool_id("t".into())
        .with_server_id("s".into())
        .with_parameters("p".into())
        .with_stack_trace("st".into())
        .with_recoverable(true)
        .with_retry_count(4);
    assert!(chrono::DateTime::parse_from_rfc3339(&e.timestamp).is_ok());
    assert_eq!(
        (
            e.tool_id.as_deref(),
            e.server_id.as_deref(),
            e.parameters.as_deref(),
            e.stack_trace.as_deref()
        ),
        (Some("t"), Some("s"), Some("p"), Some("st"))
    );
    assert!(e.is_recoverable);
    assert_eq!(e.retry_count, Some(4));
    let default = ErrorLogEntry::new("K".into(), "m".into());
    assert!(!default.is_recoverable);
    assert!(default.retry_count.is_none());
}

#[test]
fn tool_call_and_result_serialize_round_trip() {
    let call = ToolCall {
        tool_id: "t".into(),
        parameters: serde_json::json!({"a": 1}),
    };
    let back: ToolCall = serde_json::from_str(&serde_json::to_string(&call).unwrap()).unwrap();
    assert_eq!(back.parameters, call.parameters);
    let res = ToolResult {
        success: true,
        output: serde_json::json!([1]),
        error: None,
        duration_ms: 3,
    };
    let back: ToolResult = serde_json::from_str(&serde_json::to_string(&res).unwrap()).unwrap();
    assert!(back.success);
    assert_eq!(back.duration_ms, 3);
}
