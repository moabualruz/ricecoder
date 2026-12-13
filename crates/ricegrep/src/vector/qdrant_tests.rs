use super::*;

fn config(uri: &str) -> QdrantConfig {
    serde_json::from_value(serde_json::json!({
        "uri": uri,
        "collection_name": "chunks",
        "dimension": 8,
    }))
    .expect("config deserializes")
}

fn string_value(text: &str) -> Value {
    Value {
        kind: Some(Kind::StringValue(text.to_string())),
    }
}

fn int_value(number: i64) -> Value {
    Value {
        kind: Some(Kind::IntegerValue(number)),
    }
}

async fn indexer() -> VectorIndexer {
    VectorIndexer::new(config("http://127.0.0.1:1"))
        .await
        .expect("client builds lazily")
}

#[test]
fn config_defaults_are_applied() {
    let cfg = config("http://127.0.0.1:6334");
    assert_eq!(cfg.m, 32);
    assert_eq!(cfg.ef_construct, 256);
    assert_eq!(cfg.ef_search, 256);
    assert!(cfg.enable_sharding);
    assert_eq!(cfg.dimension, 8);
}

#[test]
fn config_overrides_are_respected() {
    let cfg: QdrantConfig = serde_json::from_value(serde_json::json!({
        "uri": "http://127.0.0.1:6334",
        "collection_name": "c",
        "dimension": 4,
        "m": 8,
        "ef_construct": 16,
        "ef_search": 24,
        "enable_sharding": false,
    }))
    .unwrap();
    assert_eq!((cfg.m, cfg.ef_construct, cfg.ef_search), (8, 16, 24));
    assert!(!cfg.enable_sharding);
}

#[test]
fn default_search_filters_are_empty() {
    let filters = SearchFilters::default();
    assert!(filters.language.is_none());
    assert!(filters.repository_id.is_none());
    assert!(filters.file_path_pattern.is_none());
}

#[test]
fn build_filter_returns_none_without_conditions() {
    assert!(VectorIndexer::build_filter(None).is_none());
    assert!(VectorIndexer::build_filter(Some(SearchFilters::default())).is_none());
}

#[test]
fn build_filter_collects_each_condition_in_order() {
    let filter = VectorIndexer::build_filter(Some(SearchFilters {
        language: Some("rust".into()),
        repository_id: Some(7),
        file_path_pattern: Some("src/".into()),
    }))
    .expect("filter present");
    assert_eq!(
        filter.must,
        vec![
            Condition::matches("repository_id", 7i64),
            Condition::matches("language", "rust".to_string()),
            Condition::matches_text("file_path", "src/".to_string()),
        ]
    );
}

#[test]
fn build_filter_with_single_language() {
    let filter = VectorIndexer::build_filter(Some(SearchFilters {
        language: Some("go".into()),
        ..SearchFilters::default()
    }))
    .unwrap();
    assert_eq!(filter.must.len(), 1);
}

#[test]
fn payload_helpers_only_accept_matching_kinds() {
    assert_eq!(
        payload_to_string(Some(&string_value("abc"))),
        Some("abc".to_string())
    );
    assert_eq!(payload_to_string(Some(&int_value(3))), None);
    assert_eq!(payload_to_string(Some(&Value { kind: None })), None);
    assert_eq!(payload_to_string(None), None);
    assert_eq!(payload_to_i64(Some(&int_value(42))), Some(42));
    assert_eq!(payload_to_i64(Some(&string_value("42"))), None);
    assert_eq!(payload_to_i64(None), None);
}

#[tokio::test]
async fn dimension_comes_from_config_for_both_entry_points() {
    let indexer = indexer().await;
    assert_eq!(indexer.dimension(), 8);
    assert_eq!(VectorSearchBackend::dimension(&indexer), 8);
}

#[tokio::test]
async fn shard_name_uses_repo_and_sanitized_language() {
    let indexer = indexer().await;
    let mut payload = HashMap::new();
    payload.insert("language".to_string(), string_value("C++"));
    payload.insert("repository_id".to_string(), int_value(12));
    assert_eq!(
        indexer.shard_name_for_payload(&payload).as_deref(),
        Some("chunks_shard_12_c__")
    );

    payload.remove("repository_id");
    assert_eq!(
        indexer.shard_name_for_payload(&payload).as_deref(),
        Some("chunks_shard_global_c__")
    );
}

#[tokio::test]
async fn shard_name_requires_language() {
    let indexer = indexer().await;
    let mut payload = HashMap::new();
    assert!(indexer.shard_name_for_payload(&payload).is_none());
    payload.insert("language".to_string(), string_value(""));
    assert!(indexer.shard_name_for_payload(&payload).is_none());
}

#[tokio::test]
async fn upsert_of_no_points_is_a_noop() {
    let indexer = indexer().await;
    let response = indexer.upsert_embeddings(Vec::new()).await.unwrap();
    assert!(response.result.is_none());
    assert_eq!(response.time, 0.0);
    assert_eq!(indexer.telemetry.snapshot().qdrant_calls, 0);
}

#[tokio::test]
async fn unreachable_server_surfaces_errors_and_marks_unhealthy() {
    let telemetry = Arc::new(VectorTelemetry::default());
    let health = Arc::new(VectorHealth::default());
    let indexer = VectorIndexer::with_observability(
        config("http://127.0.0.1:1"),
        telemetry.clone(),
        health.clone(),
    )
    .await
    .unwrap();

    assert!(indexer.ensure_collection().await.is_err());
    assert!(indexer.health_check().await.is_err());
    assert!(indexer
        .search_points(vec![0.0; 8], 3, Some(SearchFilters::default()))
        .await
        .is_err());
    assert!(indexer.search_vectors(vec![0.0; 8], 3, None).await.is_err());
    assert!(indexer.optimize_collection().await.is_err());

    let snapshot = telemetry.snapshot();
    assert!(snapshot.last_error.is_some());
    let status = health.status();
    assert!(!status.healthy);
    assert!(status.last_failure_message.is_some());
}

#[tokio::test]
async fn invalid_uri_fails_to_build_client() {
    assert!(VectorIndexer::new(config("not a uri")).await.is_err());
}
