use ricecoder_mcp::{
    error::{Error, ErrorContext},
    ErrorMessageFormatter, ErrorReporter,
};

fn ctx() -> ErrorContext {
    ErrorContext::new()
        .with_tool_id("grep".into())
        .with_server_id("srv".into())
        .with_parameters("p=1".into())
        .with_stack_trace("trace".into())
}

#[tokio::test]
async fn report_error_copies_all_context_fields_and_recoverability() {
    let r = ErrorReporter::new();
    r.report_error(&Error::TimeoutError(5), Some(ctx())).await;
    r.report_error(&Error::PermissionDenied("t".into()), None)
        .await;
    r.report_error(&Error::InternalError("i".into()), None)
        .await;
    let logs = r.get_logs().await;
    assert_eq!(logs.len(), 3);
    assert_eq!(logs[0].error_type, "TimeoutError");
    assert!(logs[0].is_recoverable);
    assert_eq!(logs[0].tool_id.as_deref(), Some("grep"));
    assert_eq!(logs[0].server_id.as_deref(), Some("srv"));
    assert_eq!(logs[0].parameters.as_deref(), Some("p=1"));
    assert_eq!(logs[0].stack_trace.as_deref(), Some("trace"));
    assert_eq!(logs[0].retry_count, None);
    assert!(!logs[1].is_recoverable);
}

#[tokio::test]
async fn retry_reports_carry_the_retry_count() {
    let r = ErrorReporter::default();
    r.report_error_with_retry(&Error::ConnectionError("c".into()), Some(ctx()), 3)
        .await;
    r.report_error_with_retry(&Error::ConnectionError("c".into()), None, 4)
        .await;
    let logs = r.get_logs().await;
    assert_eq!(logs[0].retry_count, Some(3));
    assert_eq!(logs[0].tool_id.as_deref(), Some("grep"));
    assert_eq!(logs[1].retry_count, Some(4));
    assert_eq!(logs[1].tool_id, None);
}

#[tokio::test]
async fn oldest_entries_are_trimmed_beyond_the_cap() {
    let r = ErrorReporter::with_max_logs(2);
    for i in 0..4 {
        r.report_error(&Error::ServerError(format!("e{i}")), None)
            .await;
    }
    r.report_error_with_retry(&Error::ServerError("e4".into()), None, 1)
        .await;
    let logs = r.get_logs().await;
    assert_eq!(logs.len(), 2);
    assert!(logs[0].message.contains("e3"));
    assert!(logs[1].message.contains("e4"));
}

#[tokio::test]
async fn filtering_clearing_and_statistics() {
    let r = ErrorReporter::new();
    let a = ErrorContext::new()
        .with_tool_id("a".into())
        .with_server_id("s1".into());
    let b = ErrorContext::new()
        .with_tool_id("b".into())
        .with_server_id("s1".into());
    r.report_error(&Error::TimeoutError(1), Some(a.clone()))
        .await;
    r.report_error(&Error::TimeoutError(1), Some(a)).await;
    r.report_error(&Error::ToolNotFound("b".into()), Some(b))
        .await;
    r.report_error(&Error::ToolNotFound("z".into()), None).await;

    assert_eq!(r.get_logs_by_type("TimeoutError").await.len(), 2);
    assert_eq!(r.get_logs_by_tool("b").await.len(), 1);
    assert_eq!(r.get_logs_by_server("s1").await.len(), 3);
    assert!(r.get_logs_by_server("nope").await.is_empty());

    let s = r.get_statistics().await;
    assert_eq!(s.total_errors, 4);
    assert_eq!(s.recoverable_errors, 2);
    assert_eq!(s.permanent_errors, 2);
    assert_eq!(s.recovery_rate(), 50.0);
    assert_eq!(s.most_common_error_type().map(|(_, n)| n), Some(2));
    assert_eq!(s.most_problematic_tool(), Some(("a".to_string(), 2)));
    assert_eq!(s.most_problematic_server(), Some(("s1".to_string(), 3)));

    r.clear_logs().await;
    assert_eq!(r.log_count().await, 0);
    let empty = r.get_statistics().await;
    assert_eq!(empty.recovery_rate(), 0.0);
    assert!(empty.most_common_error_type().is_none());
    assert!(empty.most_problematic_tool().is_none());
    assert!(empty.most_problematic_server().is_none());
}

#[test]
fn formatters_append_context_lines_and_tags() {
    let e = Error::ToolNotFound("grep".into());
    assert_eq!(ErrorMessageFormatter::format_for_user(&e), e.user_message());
    let with = ErrorMessageFormatter::format_with_context(&e, &ctx());
    assert!(with.starts_with(&e.user_message()));
    assert!(with.ends_with("\nTool: grep\nParameters: p=1\nServer: srv"));
    assert_eq!(
        ErrorMessageFormatter::format_with_context(&e, &ErrorContext::new()),
        e.user_message()
    );
    let log = ErrorMessageFormatter::format_for_logging(&e, Some(&ctx()));
    assert_eq!(
        log,
        "[ToolNotFound] Tool not found: grep [tool: grep] [server: srv] [params: p=1]"
    );
    assert_eq!(
        ErrorMessageFormatter::format_for_logging(&e, None),
        "[ToolNotFound] Tool not found: grep"
    );
}
