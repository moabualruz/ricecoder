use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use async_trait::async_trait;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;

use super::*;
use crate::{
    api::auth::RateLimitConfig,
    metadata::{MetadataStore, MetadataWriter},
    nlq::{IntentClassifier, QueryEnricher, QueryParser},
    vector::{
        fallback::{FallbackArtifacts, FallbackEngine, FallbackWeights, PmiGraph},
        qdrant::{SearchFilters as VectorFilters, VectorHit, VectorSearchBackend},
        search::{EmbeddingProvider, HybridQueryEngine},
    },
};

const API_KEY: &str = "test-key";

struct FixedEmbedding;

impl EmbeddingProvider for FixedEmbedding {
    fn dimension(&self) -> usize {
        4
    }

    fn embed_text(&self, _text: &str) -> Result<Vec<f32>> {
        Ok(vec![0.5; 4])
    }
}

struct CannedBackend {
    hits: Vec<VectorHit>,
}

#[async_trait]
impl VectorSearchBackend for CannedBackend {
    fn dimension(&self) -> usize {
        4
    }

    async fn search_vectors(
        &self,
        _vector: Vec<f32>,
        limit: usize,
        _filters: Option<VectorFilters>,
    ) -> Result<Vec<VectorHit>> {
        Ok(self.hits.iter().take(limit).cloned().collect())
    }
}

struct Harness {
    base: String,
    client: reqwest::Client,
    gateway: Arc<APIGateway>,
    index_dir: std::path::PathBuf,
    repo_dir: std::path::PathBuf,
    _tmp: TempDir,
}

impl Harness {
    async fn new(rate_limit: usize) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let meta_path = tmp.path().join("meta.bin");
        MetadataWriter::new().finalize(&meta_path).unwrap();
        let metadata = Arc::new(MetadataStore::load(&meta_path).unwrap());

        let hits = (1..=5u64)
            .map(|id| VectorHit {
                chunk_id: id,
                score: 1.0 / id as f32,
                file_path: format!("src/file_{id}.rs"),
                language: "Rust".into(),
                repository_id: Some(3),
            })
            .collect();
        let artifacts = Arc::new(FallbackArtifacts::new(Arc::new(PmiGraph::default())));
        let engine = Arc::new(HybridQueryEngine::new(
            Arc::new(FixedEmbedding),
            Arc::new(CannedBackend { hits }),
            Arc::new(FallbackEngine::new(
                artifacts.clone(),
                FallbackWeights::default(),
            )),
            artifacts,
        ));
        let coordinator = Arc::new(SearchCoordinator::new(
            QueryParser::new(256),
            IntentClassifier::with_defaults(),
            QueryEnricher::new(),
            engine,
            metadata,
            10,
        ));

        let index_dir = tmp.path().join("index");
        let benchmark_root = tmp.path().join("bench");
        let repo_dir = tmp.path().join("repo");
        std::fs::create_dir_all(repo_dir.join("src")).unwrap();
        std::fs::write(
            repo_dir.join("src/lib.rs"),
            "pub fn fast_search() {}\npub fn search_chunk() {}\n",
        )
        .unwrap();

        let gateway = Arc::new(APIGateway::new(APIGatewayConfig {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            auth_config: AuthConfig {
                api_keys: vec![API_KEY.into()],
                oauth_providers: Vec::new(),
                jwt_secret: None,
                rate_limit: RateLimitConfig {
                    requests_per_minute: rate_limit,
                    window_seconds: 60,
                    endpoint_limits: HashMap::new(),
                },
            },
            handler_config: RequestHandlerConfig {
                max_query_length: 64,
            },
            search_coordinator: coordinator,
            index_directory: index_dir.clone(),
            benchmark_root,
        }));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = gateway.router();
        tokio::spawn(async move {
            serve(listener, router).await.unwrap();
        });

        Self {
            base: format!("http://{addr}"),
            client: reqwest::Client::builder().no_proxy().build().unwrap(),
            gateway,
            index_dir,
            repo_dir,
            _tmp: tmp,
        }
    }

    async fn get(&self, path: &str) -> (u16, String) {
        let resp = self
            .client
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .unwrap();
        (resp.status().as_u16(), resp.text().await.unwrap())
    }

    async fn post(&self, path: &str, body: Value, key: Option<&str>) -> (u16, Value) {
        let mut req = self.client.post(format!("{}{path}", self.base)).json(&body);
        if let Some(key) = key {
            req = req.header("x-api-key", key);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status().as_u16();
        let text = resp.text().await.unwrap();
        let value = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, value)
    }

    async fn reindex(&self) -> Value {
        let (status, body) = self
            .post(
                "/admin/command",
                json!({"action": "reindex", "repository_path": self.repo_dir}),
                None,
            )
            .await;
        assert_eq!(status, 200, "{body}");
        body
    }
}

#[tokio::test]
async fn health_reports_ok_with_all_default_alert_rules() {
    let h = Harness::new(100).await;
    let (status, body) = h.get("/health").await;
    assert_eq!(status, 200);
    let health: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(health["healthy"], true);
    assert_eq!(health["message"], "ok");
    assert_eq!(health["alerts"].as_array().unwrap().len(), 6);
}

#[tokio::test]
async fn alerts_endpoint_reports_pending_critical_alert_after_resource_spike() {
    let h = Harness::new(100).await;
    h.gateway
        .alert_manager
        .resolve_alert("HighMemoryUsage", None, None);
    let (_, body) = h.get("/health").await;
    let health: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(health["healthy"], true, "resolved alert is not firing");

    h.gateway.vector_telemetry.record_resource_usage(
        crate::vector::observability::VectorResourceSnapshot {
            cpu_percent: 1.0,
            memory_used_bytes: 4 * 1024 * 1024 * 1024,
            disk_used_bytes: 0,
            network_sent_bytes: 0,
            network_received_bytes: 0,
        },
    );
    // The memory rule needs 30s of sustained breach, so one evaluation only reaches Pending.
    let (status, body) = h.get("/alerts").await;
    assert_eq!(status, 200);
    let alerts: Value = serde_json::from_str(&body).unwrap();
    let memory = alerts
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "HighMemoryUsage")
        .unwrap();
    assert_eq!(memory["state"], "Pending");
    assert_eq!(memory["severity"], "Critical");
}

#[tokio::test]
async fn openapi_document_lists_every_route_family() {
    let h = Harness::new(100).await;
    let (status, body) = h.get("/openapi.json").await;
    assert_eq!(status, 200);
    let doc: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(doc["openapi"], "3.0.1");
    for path in ["/search", "/health", "/alerts"] {
        assert!(doc["paths"].get(path).is_some(), "missing {path}");
    }
}

#[tokio::test]
async fn graphql_playground_points_at_graphql_endpoint() {
    let h = Harness::new(100).await;
    let (status, body) = h.get("/graphql").await;
    assert_eq!(status, 200);
    assert!(body.contains("/graphql"));
    assert!(body.to_lowercase().contains("graphiql"));
}

#[tokio::test]
async fn rest_search_requires_a_valid_api_key() {
    let h = Harness::new(100).await;
    let (status, body) = h
        .post("/search", json!({"query": "find rust parsers"}), None)
        .await;
    assert_eq!(status, 401);
    assert_eq!(body["kind"], "authentication");
    assert_eq!(body["error"], "missing API key");

    let (status, body) = h
        .post(
            "/search",
            json!({"query": "find rust parsers"}),
            Some("wrong"),
        )
        .await;
    assert_eq!(status, 401);
    assert_eq!(body["error"], "invalid API key");
}

#[tokio::test]
async fn rest_search_returns_ranked_hits_with_limit_and_metadata_fallback() {
    let h = Harness::new(100).await;
    let (status, body) = h
        .post(
            "/search",
            json!({"query": "find rust parsers", "limit": 3}),
            Some(API_KEY),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let results = body["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert_eq!(body["total_found"], 3);
    assert!(!body["request_id"].as_str().unwrap().is_empty());
    let scores: Vec<f64> = results
        .iter()
        .map(|r| r["score"].as_f64().unwrap())
        .collect();
    assert!(
        scores.windows(2).all(|w| w[0] >= w[1]),
        "scores must be descending: {scores:?}"
    );
    for result in results {
        let path = result["metadata"]["file_path"].as_str().unwrap();
        assert!(path.starts_with("src/file_"), "{path}");
        assert_eq!(result["metadata"]["language"], "Rust");
        assert_eq!(result["metadata"]["repository_id"], 3);
        assert!(result["highlights"].as_array().unwrap().len() <= 3);
    }
}

#[tokio::test]
async fn rest_search_rejects_overlong_and_empty_queries() {
    let h = Harness::new(100).await;
    let (status, body) = h
        .post("/search", json!({"query": "x".repeat(65)}), Some(API_KEY))
        .await;
    assert_eq!(status, 500);
    assert_eq!(body["kind"], "handler");
    assert!(body["error"].as_str().unwrap().contains("max length 64"));

    let (status, body) = h
        .post("/search", json!({"query": "   "}), Some(API_KEY))
        .await;
    assert_eq!(status, 500);
    assert!(body["error"].as_str().unwrap().contains("query is empty"));
}

#[tokio::test]
async fn rest_search_is_rate_limited_per_key() {
    let h = Harness::new(2).await;
    for _ in 0..2 {
        let (status, _) = h
            .post(
                "/search",
                json!({"query": "rate limit probe"}),
                Some(API_KEY),
            )
            .await;
        assert_eq!(status, 200);
    }
    let (status, body) = h
        .post(
            "/search",
            json!({"query": "rate limit probe"}),
            Some(API_KEY),
        )
        .await;
    assert_eq!(status, 429);
    assert_eq!(body["kind"], "rate_limit");
}

#[tokio::test]
async fn graphql_search_returns_results_and_errors() {
    let h = Harness::new(100).await;
    let query = "{ search(input: {query: \"find rust parsers\", limit: 2}) { totalFound requestId results { chunkId score metadata { filePath language repositoryId } } } }";
    let resp = h
        .client
        .post(format!("{}/graphql", h.base))
        .header("x-api-key", API_KEY)
        .json(&json!({"query": query}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let body: Value = resp.json().await.unwrap();
    assert!(body.get("errors").is_none(), "{body}");
    let search = &body["data"]["search"];
    assert_eq!(search["totalFound"], 2);
    let results = search["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["metadata"]["language"], "Rust");
    assert_eq!(results[0]["metadata"]["repositoryId"], 3);

    let resp = h
        .client
        .post(format!("{}/graphql", h.base))
        .header("x-api-key", "nope")
        .json(&json!({"query": query}))
        .send()
        .await
        .unwrap();
    let body: Value = resp.json().await.unwrap();
    let message = body["errors"][0]["message"].as_str().unwrap();
    assert!(message.contains("invalid API key"), "{message}");
}

#[tokio::test]
async fn graphql_filters_and_ranking_inputs_are_accepted() {
    let h = Harness::new(100).await;
    let query = "{ search(input: {query: \"parsers\", filters: {repositoryId: 3, language: \"rust\", filePathPattern: \"src\"}, ranking: {lexicalWeight: 0.5, semanticWeight: 0.5, rrfK: 60}, timeoutMs: 100}) { totalFound } }";
    let body: Value = h
        .client
        .post(format!("{}/graphql", h.base))
        .header("x-api-key", API_KEY)
        .json(&json!({"query": query}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(body.get("errors").is_none(), "{body}");
    assert_eq!(body["data"]["search"]["totalFound"], 5);
}

#[tokio::test]
async fn handle_search_goes_through_auth_and_coordinator() {
    let h = Harness::new(100).await;
    let request = SearchRequest {
        query: "direct call".into(),
        limit: Some(1),
        filters: None,
        ranking: None,
        timeout_ms: None,
    };
    let response = h
        .gateway
        .handle_search(
            request.clone(),
            AuthCredentials::with_api_key(API_KEY),
            "direct",
        )
        .await
        .unwrap();
    assert_eq!(response.results.len(), 1);

    let err = h
        .gateway
        .handle_search(request, AuthCredentials::with_api_key("bad"), "direct")
        .await
        .unwrap_err();
    assert!(matches!(err, GatewayError::Authentication(_)));
}

#[tokio::test]
async fn start_fails_when_address_is_taken() {
    let h = Harness::new(100).await;
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = occupied.local_addr().unwrap();
    let mut config = (*h.gateway.config).clone();
    config.bind_addr = addr;
    let gateway = APIGateway::new(config);
    let err = gateway.start().await.unwrap_err();
    assert!(matches!(err, GatewayError::Internal(_)));
}

#[tokio::test]
async fn alert_ack_and_resolve_round_trip() {
    let h = Harness::new(100).await;
    let (status, body) = h
        .post("/alerts/HighCpuUsage/ack", json!({"actor": "oncall"}), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["acknowledged"], true);
    assert_eq!(body["acknowledged_by"], "oncall");

    let (status, body) = h
        .post(
            "/alerts/HighCpuUsage/resolve",
            json!({"actor": "oncall", "note": "scaled up"}),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["state"], "Resolved");
    assert_eq!(body["resolution_note"], "scaled up");

    let (status, body) = h.post("/alerts/Nope/ack", json!({}), None).await;
    assert_eq!(status, 500);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("alert Nope not found"));
    let (status, _) = h.post("/alerts/Nope/resolve", json!({}), None).await;
    assert_eq!(status, 500);
}

#[tokio::test]
async fn metrics_endpoint_exposes_prometheus_text_and_feeds_history() {
    let h = Harness::new(100).await;
    let (status, body) = h.get("/metrics").await;
    assert_eq!(status, 200);
    assert!(body.contains("# HELP"), "{body}");
    assert!(body.contains("# TYPE"));

    let (status, body) = h.get("/metrics/history?minutes=5").await;
    assert_eq!(status, 200);
    let history: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert!(history[0]["timestamp"].is_string());

    let (status, body) = h.get("/metrics/history?minutes=0&bucket_minutes=999").await;
    assert_eq!(status, 200);
    let bucketed: Value = serde_json::from_str(&body).unwrap();
    assert!(bucketed.is_array());

    let (status, _) = h.get("/metrics/history?minutes=abc").await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn admin_commands_validate_parameters() {
    let h = Harness::new(100).await;
    let (status, body) = h
        .post("/admin/command", json!({"action": "reindex"}), None)
        .await;
    assert_eq!(status, 500);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("repository_path is required for reindex"));

    let (status, body) = h
        .post(
            "/admin/command",
            json!({"action": "update_config", "config_value": "1"}),
            None,
        )
        .await;
    assert_eq!(status, 500);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("config_key is required"));

    let (status, body) = h
        .post(
            "/admin/command",
            json!({"action": "update_config", "config_key": "k"}),
            None,
        )
        .await;
    assert_eq!(status, 500);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("config_value is required"));

    let (status, body) = h
        .post(
            "/admin/command",
            json!({"action": "update_config", "config_key": "k", "config_value": "v"}),
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(body["summary"], "updated config k");
    assert_eq!(body["action"], "update_config");

    let (status, body) = h
        .post("/admin/command", json!({"action": "explode"}), None)
        .await;
    assert_eq!(status, 422, "{body}");
}

#[tokio::test]
async fn admin_reindex_optimize_and_clear_cache() {
    let h = Harness::new(100).await;
    let (status, body) = h
        .post("/admin/command", json!({"action": "optimize"}), None)
        .await;
    assert_eq!(status, 500, "optimizing a missing index must fail: {body}");

    let body = h.reindex().await;
    assert_eq!(body["action"], "reindex");
    assert!(body["stats"]["chunks_indexed"].as_u64().unwrap() > 0);
    assert!(body["summary"].as_str().unwrap().contains("chunks"));

    let (status, body) = h
        .post("/admin/command", json!({"action": "optimize"}), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["summary"], "index optimized");

    let cache = h.index_dir.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let (status, body) = h
        .post("/admin/command", json!({"action": "clear_cache"}), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["summary"], "cache cleared");
    assert!(!cache.exists());
}

#[tokio::test]
async fn benchmark_endpoint_runs_single_mode_and_suite_against_the_index() {
    let h = Harness::new(100).await;
    h.reindex().await;

    let (status, body) = h
        .post(
            "/benchmarks/run",
            json!({"mode": "bm25", "queries": [{"id": "q1", "query": "fast_search", "expected_chunk_ids": [], "k": 3}]}),
            None,
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["mode"], "bm25");
    assert_eq!(body["result"]["total_queries"], 1);
    assert_eq!(body["summary"], "run 1 benchmark queries");

    let (status, body) = h
        .post("/benchmarks/run", json!({"run_suite": true}), None)
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["summary"], "completed 4 benchmark runs");
    let results = body["results"].as_object().unwrap();
    for mode in ["bm25", "ann", "hybrid", "fallback"] {
        assert!(results.contains_key(mode), "missing {mode}");
    }
}

#[tokio::test]
async fn every_documented_openapi_operation_is_routed() {
    let h = Harness::new(100).await;
    let (_, body) = h.get("/openapi.json").await;
    let doc: Value = serde_json::from_str(&body).unwrap();
    let paths = doc["paths"].as_object().unwrap();
    assert!(paths.len() >= 7);
    for (path, operations) in paths {
        let concrete = path.replace("{name}", "HighCpuUsage");
        for method in operations.as_object().unwrap().keys() {
            let url = format!("{}{}", h.base, concrete);
            let request = match method.as_str() {
                "get" => h.client.get(&url),
                "post" => h
                    .client
                    .post(&url)
                    .header("x-api-key", API_KEY)
                    .json(&json!({"query": "doc probe"})),
                other => panic!("unexpected method {other}"),
            };
            let status = request.send().await.unwrap().status().as_u16();
            assert!(
                status != 404 && status != 405,
                "{method} {path} is documented but not routed ({status})"
            );
        }
    }
}

#[test]
fn openapi_schema_references_all_resolve() {
    let doc = crate::api::openapi::openapi_document();
    let schemas = doc["components"]["schemas"].as_object().unwrap();
    let mut refs = Vec::new();
    collect_refs(&doc, &mut refs);
    assert!(!refs.is_empty());
    for reference in refs {
        let name = reference.strip_prefix("#/components/schemas/").unwrap();
        assert!(schemas.contains_key(name), "dangling $ref {reference}");
    }
    for required in [
        "SearchRequest",
        "SearchResponse",
        "HealthStatus",
        "AlertSummary",
    ] {
        assert!(schemas.contains_key(required), "{required}");
    }
}

fn collect_refs(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                if key == "$ref" {
                    out.push(inner.as_str().unwrap().to_string());
                } else {
                    collect_refs(inner, out);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_refs(item, out)),
        _ => {}
    }
}
