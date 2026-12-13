use super::*;

#[test]
fn file_content_formatting_handles_offsets_past_the_end() {
    let content = "one\ntwo\n";
    let beyond = format_file_content("f", content, 10, 5);
    assert_eq!(beyond, "<file>\n(End of file - total 2 lines)\n</file>");
    let huge = format_file_content("f", content, usize::MAX, usize::MAX);
    assert_eq!(huge, beyond);
}

#[test]
fn numbered_reads_with_large_offsets_return_an_empty_window() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("short.txt");
    std::fs::write(&file, "only line\n").unwrap();
    let out = read_file_numbered(file.to_str().unwrap(), Some(50), Some(5)).unwrap();
    assert!(!out.contains("only line"));
    assert!(out.contains("(End of file - total 1 lines)"));
}

#[tokio::test]
async fn server_search_keeps_language_and_repository_filters_without_a_path_pattern() {
    use axum::{extract::State, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};

    let seen: Arc<Mutex<Vec<SearchRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/search",
            post(
                |State(seen): State<Arc<Mutex<Vec<SearchRequest>>>>,
                 Json(request): Json<SearchRequest>| async move {
                    seen.lock().unwrap().push(request);
                    Json(SearchResponse {
                        results: Vec::new(),
                        total_found: 0,
                        query_time_ms: 0.0,
                        request_id: "r".into(),
                    })
                },
            ),
        )
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let runtime = RuntimeConfig {
        endpoint,
        server_enabled: true,
        json: false,
        quiet: true,
        config_root: PathBuf::from("/nonexistent-config-root"),
    };
    let args = SearchArgs {
        query: "widget".into(),
        paths: Vec::new(),
        max_count: None,
        repository_id: Some(8),
        language: Some("rust".into()),
        file_path_pattern: None,
        json: false,
        flags: SearchFlags::default(),
    };
    run_search(&runtime, args).await.unwrap();

    let seen = seen.lock().unwrap();
    let filters = seen[0].filters.as_ref().expect("filters must be forwarded");
    assert_eq!(filters.language.as_deref(), Some("rust"));
    assert_eq!(filters.repository_id, Some(8));
    assert!(filters.file_path_pattern.is_none());
}

#[tokio::test]
async fn server_search_sends_no_filters_when_none_were_requested() {
    use axum::{extract::State, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};

    let seen: Arc<Mutex<Vec<SearchRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/search",
            post(
                |State(seen): State<Arc<Mutex<Vec<SearchRequest>>>>,
                 Json(request): Json<SearchRequest>| async move {
                    seen.lock().unwrap().push(request);
                    Json(SearchResponse {
                        results: Vec::new(),
                        total_found: 0,
                        query_time_ms: 0.0,
                        request_id: "r".into(),
                    })
                },
            ),
        )
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let runtime = RuntimeConfig {
        endpoint,
        server_enabled: true,
        json: false,
        quiet: true,
        config_root: PathBuf::from("/nonexistent-config-root"),
    };
    let args = SearchArgs {
        query: "widget".into(),
        paths: Vec::new(),
        max_count: None,
        repository_id: None,
        language: None,
        file_path_pattern: None,
        json: false,
        flags: SearchFlags::default(),
    };
    run_search(&runtime, args).await.unwrap();
    assert!(seen.lock().unwrap()[0].filters.is_none());
}
