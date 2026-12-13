use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU32, Ordering},
        Arc, Mutex,
    },
    time::{Duration, SystemTime},
};

use async_trait::async_trait;
use ricecoder_mcp::{
    error::{Error, Result, ToolError},
    metadata::{ParameterMetadata, ToolMetadata, ToolSource},
    tool_execution::{ToolExecutionContext, ToolExecutionResult, ToolExecutor},
    tool_orchestration::{
        PipelineExecutionContext, PipelineStats, PipelineStep, ToolOrchestrator, ToolPipeline,
    },
};
use serde_json::json;

/// Executor double: tools listed in `tools` exist; a tool fails while its remaining failure
/// budget is above zero.
#[derive(Default)]
struct FakeExecutor {
    tools: HashMap<String, ToolMetadata>,
    failures_left: Mutex<HashMap<String, u32>>,
    order: Mutex<Vec<String>>,
    calls: AtomicU32,
    metadata_error: bool,
}

impl FakeExecutor {
    fn with_tools(names: &[&str]) -> Self {
        let mut e = Self::default();
        for n in names {
            e.tools.insert(n.to_string(), meta(n, vec![]));
        }
        e
    }

    fn fail(self, tool: &str, times: u32) -> Self {
        self.failures_left
            .lock()
            .unwrap()
            .insert(tool.into(), times);
        self
    }
}

fn meta(name: &str, params: Vec<ParameterMetadata>) -> ToolMetadata {
    let mut m = ToolMetadata::new(
        name.into(),
        name.into(),
        "d".into(),
        "c".into(),
        "object".into(),
        ToolSource::Custom,
    );
    m.parameters = params;
    m
}

#[async_trait]
impl ToolExecutor for FakeExecutor {
    async fn execute(&self, c: &ToolExecutionContext) -> Result<ToolExecutionResult> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.order.lock().unwrap().push(c.tool_name.clone());
        let mut left = self.failures_left.lock().unwrap();
        let fail = match left.get_mut(&c.tool_name) {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        };
        Ok(ToolExecutionResult {
            tool_name: c.tool_name.clone(),
            success: !fail,
            result: (!fail).then(|| json!({"params": c.parameters.len()})),
            error: fail.then(|| {
                ToolError::new(c.tool_name.clone(), "boom".into(), "execution_error".into())
            }),
            execution_time_ms: 1,
            timestamp: SystemTime::now(),
            metadata: HashMap::new(),
        })
    }

    async fn validate_parameters(
        &self,
        _: &str,
        _: &HashMap<String, serde_json::Value>,
    ) -> Result<()> {
        Ok(())
    }

    async fn get_tool_metadata(&self, name: &str) -> Result<Option<ToolMetadata>> {
        if self.metadata_error {
            return Err(Error::ServerError("meta down".into()));
        }
        Ok(self.tools.get(name).cloned())
    }

    async fn list_tools(&self) -> Result<Vec<ToolMetadata>> {
        Ok(self.tools.values().cloned().collect())
    }

    fn generate_cache_key(&self, c: &ToolExecutionContext) -> String {
        c.tool_name.clone()
    }

    fn is_cache_result_valid(&self, _: &ToolExecutionResult, _: &ToolExecutionContext) -> bool {
        true
    }
}

fn step(id: &str, tool: &str, deps: &[&str]) -> PipelineStep {
    PipelineStep {
        tool_name: tool.into(),
        parameters: HashMap::new(),
        depends_on: deps.iter().map(|d| d.to_string()).collect(),
        timeout_seconds: None,
        retry_count: 0,
        step_id: id.into(),
    }
}

fn pipeline(id: &str, steps: Vec<PipelineStep>) -> ToolPipeline {
    ToolPipeline {
        id: id.into(),
        name: format!("{id} pipeline"),
        description: "d".into(),
        steps,
        max_execution_time_seconds: 30,
        created_at: SystemTime::now() - Duration::from_secs(10),
    }
}

fn run(id: &str) -> PipelineExecutionContext {
    PipelineExecutionContext {
        pipeline_id: id.into(),
        user_id: Some("u".into()),
        session_id: None,
        parameters: HashMap::from([("global".to_string(), json!(1))]),
        metadata: HashMap::new(),
    }
}

fn tool_ctx(tool: &str) -> ToolExecutionContext {
    ToolExecutionContext {
        tool_name: tool.into(),
        parameters: HashMap::from([("k".to_string(), json!("v"))]),
        user_id: None,
        session_id: None,
        timeout: Duration::from_secs(1),
        metadata: HashMap::new(),
    }
}

fn orchestrator(e: FakeExecutor) -> (ToolOrchestrator, Arc<FakeExecutor>) {
    let e = Arc::new(e);
    (ToolOrchestrator::new(e.clone()), e)
}

#[tokio::test]
async fn registration_rejects_structurally_invalid_pipelines() {
    let (o, _) = orchestrator(FakeExecutor::with_tools(&["a"]));
    let err = o
        .register_pipeline(pipeline("p", vec![]))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ValidationError(m) if m.contains("at least one step")));
    let err = o
        .register_pipeline(pipeline(
            "p",
            vec![step("s", "a", &[]), step("s", "a", &[])],
        ))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ValidationError(m) if m.contains("Duplicate step ID: s")));
    let err = o
        .register_pipeline(pipeline("p", vec![step("s", "a", &["ghost"])]))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ValidationError(m) if m.contains("unknown step 'ghost'")));
    assert!(o.list_pipelines().await.is_empty());
}

#[tokio::test]
async fn registration_validates_tools_and_parameters_against_metadata() {
    let mut e = FakeExecutor::with_tools(&["plain"]);
    e.tools.insert(
        "typed".into(),
        meta(
            "typed",
            vec![
                ParameterMetadata::new("must".into(), "string".into(), "d".into(), true),
                ParameterMetadata::new("opt".into(), "string".into(), "d".into(), false),
            ],
        ),
    );
    let (o, _) = orchestrator(e);

    let err = o
        .register_pipeline(pipeline("p", vec![step("s", "missing", &[])]))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ToolNotFound(m) if m.contains("'missing'") && m.contains("'s'")));

    let mut unknown = step("s", "typed", &[]);
    unknown.parameters.insert("nope".into(), json!(1));
    let err = o
        .register_pipeline(pipeline("p", vec![unknown]))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::ParameterValidationError(m) if m.contains("Unknown parameter 'nope'"))
    );

    let mut null_required = step("s", "typed", &[]);
    null_required.parameters.insert("must".into(), json!(null));
    let err = o
        .register_pipeline(pipeline("p", vec![null_required]))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ParameterValidationError(m) if m.contains("is null")));

    let err = o
        .register_pipeline(pipeline("p", vec![step("s", "typed", &[])]))
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::ParameterValidationError(m) if m.contains("Missing required parameter 'must'"))
    );

    let mut ok = step("s", "typed", &[]);
    ok.parameters.insert("must".into(), json!("x"));
    o.register_pipeline(pipeline("good", vec![ok]))
        .await
        .unwrap();
    assert_eq!(o.list_pipelines().await.len(), 1);
}

#[tokio::test]
async fn metadata_lookup_failure_is_reported_as_validation_error() {
    let mut e = FakeExecutor::with_tools(&["a"]);
    e.metadata_error = true;
    let (o, _) = orchestrator(e);
    let err = o
        .register_pipeline(pipeline("p", vec![step("s", "a", &[])]))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::ValidationError(m) if m.contains("meta down")));
}

#[tokio::test]
async fn steps_run_in_dependency_order_and_results_are_cached() {
    let (o, e) = orchestrator(FakeExecutor::with_tools(&["fetch", "parse", "store"]));
    o.register_pipeline(pipeline(
        "etl",
        vec![
            step("c", "store", &["b"]),
            step("b", "parse", &["a"]),
            step("a", "fetch", &[]),
        ],
    ))
    .await
    .unwrap();

    let r = o.execute_pipeline(&run("etl")).await.unwrap();
    assert!(r.success);
    assert!(r.error.is_none());
    assert_eq!(r.step_results.len(), 3);
    assert_eq!(*e.order.lock().unwrap(), ["fetch", "parse", "store"]);
    // pipeline parameters are merged into every step
    assert_eq!(r.step_results["a"].result, Some(json!({"params": 1})));

    let stats = o.get_pipeline_stats("etl").await.unwrap();
    assert_eq!(
        (
            stats.total_executions,
            stats.successful_executions,
            stats.failed_executions
        ),
        (1, 1, 0)
    );
    assert_eq!(stats.success_rate(), 100.0);

    // identical run is served from cache and does not hit the executor again
    let again = o.execute_pipeline(&run("etl")).await.unwrap();
    assert!(again.success);
    assert_eq!(e.calls.load(Ordering::SeqCst), 3);
    assert_eq!(
        o.get_pipeline_stats("etl").await.unwrap().total_executions,
        1
    );

    // different parameters bypass the cache
    let mut other = run("etl");
    other.parameters.insert("global".into(), json!(2));
    o.execute_pipeline(&other).await.unwrap();
    assert_eq!(e.calls.load(Ordering::SeqCst), 6);
    assert!(o.get_pipeline_stats("nope").await.is_none());
}

#[tokio::test]
async fn unknown_pipeline_and_unsatisfiable_dependencies_are_errors() {
    let (o, _) = orchestrator(FakeExecutor::with_tools(&["a"]));
    let err = o.execute_pipeline(&run("ghost")).await.unwrap_err();
    assert!(matches!(err, Error::ValidationError(m) if m.contains("Pipeline not found: ghost")));

    o.register_pipeline(pipeline(
        "loop",
        vec![step("x", "a", &["y"]), step("y", "a", &["x"])],
    ))
    .await
    .unwrap();
    let err = o.execute_pipeline(&run("loop")).await.unwrap_err();
    assert!(matches!(err, Error::ValidationError(m) if m.contains("circular")));
}

#[tokio::test]
async fn a_failing_step_fails_the_pipeline_with_the_last_error() {
    let (o, e) = orchestrator(FakeExecutor::with_tools(&["bad"]).fail("bad", 10));
    o.register_pipeline(pipeline("p", vec![step("s", "bad", &[])]))
        .await
        .unwrap();
    let err = o.execute_pipeline(&run("p")).await.unwrap_err();
    assert!(
        matches!(err, Error::ExecutionError(m) if m.contains("failed after 1 attempts") && m.contains("boom"))
    );
    assert_eq!(e.calls.load(Ordering::SeqCst), 1);
    assert!(
        o.get_pipeline_stats("p").await.is_none(),
        "failed runs are not recorded as successful stats"
    );
}

#[tokio::test]
async fn retries_recover_from_transient_tool_failures() {
    let (o, e) = orchestrator(FakeExecutor::with_tools(&["flaky"]).fail("flaky", 1));
    let mut s = step("s", "flaky", &[]);
    s.retry_count = 1;
    s.timeout_seconds = Some(5);
    o.register_pipeline(pipeline("p", vec![s])).await.unwrap();
    let r = o.execute_pipeline(&run("p")).await.unwrap();
    assert!(r.success);
    assert_eq!(e.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn execute_tool_caches_only_successes() {
    let (o, e) = orchestrator(FakeExecutor::with_tools(&["ok", "bad"]).fail("bad", 2));
    assert!(o.execute_tool(&tool_ctx("ok")).await.unwrap().success);
    assert!(o.execute_tool(&tool_ctx("ok")).await.unwrap().success);
    assert_eq!(e.calls.load(Ordering::SeqCst), 1);

    assert!(!o.execute_tool(&tool_ctx("bad")).await.unwrap().success);
    assert!(!o.execute_tool(&tool_ctx("bad")).await.unwrap().success);
    assert_eq!(e.calls.load(Ordering::SeqCst), 3);
    assert!(o.execute_tool(&tool_ctx("bad")).await.unwrap().success);
}

#[tokio::test]
async fn references_in_parameters_are_left_untouched() {
    let mut e = FakeExecutor::with_tools(&[]);
    e.tools.insert(
        "a".into(),
        meta(
            "a",
            vec![ParameterMetadata::new(
                "input".into(),
                "string".into(),
                "d".into(),
                false,
            )],
        ),
    );
    let (o, e) = orchestrator(e);
    let mut s = step("s", "a", &[]);
    s.parameters
        .insert("input".into(), json!("${other.output}"));
    o.register_pipeline(pipeline("p", vec![s])).await.unwrap();
    assert!(o.execute_pipeline(&run("p")).await.unwrap().success);
    assert_eq!(e.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn pipeline_stats_success_rate_handles_zero_runs() {
    let s = PipelineStats {
        pipeline_id: "p".into(),
        total_executions: 0,
        successful_executions: 0,
        failed_executions: 0,
        total_execution_time_ms: 0,
        average_execution_time_ms: 0.0,
        last_execution: None,
    };
    assert_eq!(s.success_rate(), 0.0);
    let s = PipelineStats {
        total_executions: 4,
        successful_executions: 1,
        ..s
    };
    assert_eq!(s.success_rate(), 25.0);
}
