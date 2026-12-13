use std::path::{Path, PathBuf};

use axum::{http::StatusCode, routing::post, Json, Router};
use ricegrep::api::models::{SearchResponse, SearchResult};
use ricegrep::chunking::{ChunkMetadata, LanguageKind};
use serde_json::json;
use tempfile::TempDir;

use super::*;

fn runtime() -> RuntimeConfig {
    RuntimeConfig {
        endpoint: "http://127.0.0.1:1".into(),
        server_enabled: false,
        json: false,
        quiet: true,
        config_root: PathBuf::from("/nonexistent-config-root"),
    }
}

fn mcp(show_all: bool, endpoint: Option<String>) -> RicegrepMcp {
    RicegrepMcp::new(runtime(), endpoint, show_all)
}

fn workspace() -> TempDir {
    let dir = tempfile::Builder::new().prefix("rgmcp").tempdir().unwrap();
    std::fs::write(
        dir.path().join("alpha.rs"),
        "fn needle() {}\nfn other() {}\nfn needle_two() {}\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("beta.txt"), "a needle in text\n").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub/gamma.rs"), "// nothing here\n").unwrap();
    dir
}

fn text_of(result: &CallToolResult) -> String {
    let value = serde_json::to_value(result).unwrap();
    value["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn path_str(dir: &TempDir) -> String {
    dir.path().to_string_lossy().to_string()
}

fn grep_input(pattern: &str, dir: &TempDir) -> GrepToolInput {
    GrepToolInput {
        pattern: pattern.into(),
        include: None,
        path: Some(path_str(dir)),
        max_results: None,
    }
}

fn server_result(path: &str, line: u32) -> SearchResult {
    SearchResult {
        chunk_id: 1,
        score: 0.9,
        content: "served by mock".into(),
        metadata: ChunkMetadata {
            chunk_id: 1,
            repository_id: None,
            file_path: PathBuf::from(path),
            language: LanguageKind::Rust,
            start_line: line,
            end_line: line,
            token_count: 0,
            checksum: String::new(),
        },
        highlights: Vec::new(),
    }
}

async fn spawn_server(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[test]
fn read_edit_write_tools_are_hidden_unless_all_tools_enabled() {
    let default = mcp(false, None);
    for hidden in ["rice_read", "rice_edit", "rice_write"] {
        assert!(!default.is_tool_allowed(hidden), "{hidden}");
    }
    for shown in [
        "grep",
        "rice_grep",
        "rice_nl_search",
        "rice_glob",
        "rice_list",
    ] {
        assert!(default.is_tool_allowed(shown), "{shown}");
    }
    let all = mcp(true, None);
    assert!(all.is_tool_allowed("rice_write"));
}

#[test]
fn server_info_enables_tools_capability() {
    let info = mcp(false, None).get_info();
    assert!(info.capabilities.tools.is_some());
}

#[tokio::test]
async fn grep_groups_matches_by_file_with_line_numbers() {
    let dir = workspace();
    let result = mcp(false, None)
        .grep(Parameters(grep_input("needle", &dir)))
        .await
        .unwrap();
    let text = text_of(&result);
    assert!(text.starts_with("Found 3 matches"), "{text}");
    let alpha = dir.path().join("alpha.rs");
    assert!(text.contains(&format!("{}:", alpha.display())), "{text}");
    assert!(text.contains("  Line 1: fn needle() {}"), "{text}");
    assert!(text.contains("  Line 3: fn needle_two() {}"), "{text}");
    assert!(text.contains("  Line 1: a needle in text"), "{text}");
    assert!(!text.contains("other"));
    let structured = result.structured_content.expect("structured results");
    assert_eq!(structured["total_found"], 3);
}

#[tokio::test]
async fn grep_reports_no_files_for_missing_pattern() {
    let dir = workspace();
    let result = mcp(false, None)
        .grep(Parameters(grep_input("zzz-not-present", &dir)))
        .await
        .unwrap();
    assert_eq!(text_of(&result), "No files found");
}

#[tokio::test]
async fn grep_include_filters_files_by_glob() {
    let dir = workspace();
    let mut input = grep_input("needle", &dir);
    input.include = Some("*.txt".into());
    let text = text_of(
        &mcp(false, None)
            .grep_opencode(Parameters(input))
            .await
            .unwrap(),
    );
    assert!(text.starts_with("Found 1 matches"), "{text}");
    assert!(text.contains("beta.txt"));
    assert!(!text.contains("alpha.rs"));
}

#[tokio::test]
async fn grep_treats_invalid_regex_as_literal_text() {
    let dir = workspace();
    std::fs::write(dir.path().join("regexy.txt"), "call foo( now\n").unwrap();
    let text = text_of(
        &mcp(false, None)
            .grep(Parameters(grep_input("foo(", &dir)))
            .await
            .unwrap(),
    );
    assert!(text.contains("Line 1: call foo( now"), "{text}");
}

#[tokio::test]
async fn grep_notes_when_results_were_cut_at_max_results() {
    let dir = workspace();
    let mut input = grep_input("needle", &dir);
    input.max_results = Some(2);
    let text = text_of(&mcp(false, None).grep(Parameters(input)).await.unwrap());
    let shown = text.lines().filter(|l| l.contains("  Line ")).count();
    assert_eq!(shown, 2, "{text}");
    assert!(text.contains("Results are truncated"), "{text}");
}

#[tokio::test]
async fn grep_does_not_claim_truncation_when_everything_fits() {
    let dir = workspace();
    let mut input = grep_input("needle", &dir);
    input.max_results = Some(3);
    let text = text_of(&mcp(false, None).grep(Parameters(input)).await.unwrap());
    assert!(!text.contains("truncated"), "{text}");
}

#[tokio::test]
async fn nl_search_with_a_path_searches_inside_that_path() {
    let dir = workspace();
    let input = NlSearchToolInput {
        query: "needle".into(),
        include: None,
        path: Some(path_str(&dir)),
        max_results: None,
        answer: None,
        no_rerank: None,
    };
    let text = text_of(&mcp(false, None).nl_search(Parameters(input)).await.unwrap());
    assert!(text.starts_with("Found 3 matches"), "{text}");
}

#[tokio::test]
async fn nl_search_notes_unsupported_options_and_honours_limit() {
    let dir = workspace();
    let input = NlSearchToolInput {
        query: "needle".into(),
        include: Some("*.rs".into()),
        path: Some(path_str(&dir)),
        max_results: Some(1),
        answer: Some(true),
        no_rerank: Some(true),
    };
    let text = text_of(&mcp(false, None).nl_search(Parameters(input)).await.unwrap());
    assert!(
        text.starts_with("Answer generation is not available"),
        "{text}"
    );
    assert!(text.contains("Rerank disable is not supported"), "{text}");
    assert!(text.contains("Found 1 matches"), "{text}");
}

#[tokio::test]
async fn glob_and_list_report_matching_entries() {
    let dir = workspace();
    let root = path_str(&dir);
    let glob = mcp(false, None)
        .glob(Parameters(GlobToolInput {
            pattern: format!("{root}/**/*.rs"),
            path: Some(root.clone()),
            include_dirs: None,
            ignore_case: None,
        }))
        .await
        .unwrap();
    let globbed = text_of(&glob);
    assert!(globbed.contains("alpha.rs"), "{globbed}");
    assert!(globbed.contains("gamma.rs"), "{globbed}");
    assert!(!globbed.contains("beta.txt"));

    let list = mcp(false, None)
        .list(Parameters(ListToolInput {
            path: Some(root),
            pattern: Some("ALPHA".into()),
            ignore_case: Some(true),
        }))
        .await
        .unwrap();
    let listed = text_of(&list);
    assert!(listed.starts_with("f "), "{listed}");
    assert!(listed.ends_with("alpha.rs"), "{listed}");
}

#[tokio::test]
async fn list_errors_for_missing_directory() {
    let err = mcp(false, None)
        .list(Parameters(ListToolInput {
            path: Some("/definitely/not/here".into()),
            pattern: None,
            ignore_case: None,
        }))
        .await
        .unwrap_err();
    assert!(err.message.contains("No such file"), "{}", err.message);
}

#[tokio::test]
async fn read_returns_numbered_lines_and_rejects_binary_and_missing_files() {
    let dir = workspace();
    let alpha = dir.path().join("alpha.rs").to_string_lossy().to_string();
    let result = mcp(true, None)
        .read(Parameters(ReadToolInput {
            path: alpha.clone(),
            offset: Some(1),
            limit: Some(1),
        }))
        .await
        .unwrap();
    let text = text_of(&result);
    assert!(text.contains("fn other() {}"), "{text}");
    assert!(!text.contains("fn needle() {}"), "{text}");

    let binary = dir.path().join("blob.bin");
    std::fs::write(&binary, [0u8, 159, 146, 150]).unwrap();
    let err = mcp(true, None)
        .read(Parameters(ReadToolInput {
            path: binary.to_string_lossy().to_string(),
            offset: None,
            limit: None,
        }))
        .await
        .unwrap_err();
    assert!(
        err.message.contains("Cannot read binary file"),
        "{}",
        err.message
    );

    let invalid = dir.path().join("latin1.txt");
    std::fs::write(&invalid, b"caf\xe9 au lait\n").unwrap();
    let err = mcp(true, None)
        .read(Parameters(ReadToolInput {
            path: invalid.to_string_lossy().to_string(),
            offset: None,
            limit: None,
        }))
        .await
        .unwrap_err();
    assert!(err.message.contains("invalid UTF-8"), "{}", err.message);

    let err = mcp(true, None)
        .read(Parameters(ReadToolInput {
            path: dir.path().join("nope.rs").to_string_lossy().to_string(),
            offset: None,
            limit: None,
        }))
        .await
        .unwrap_err();
    assert!(
        err.message.contains("Failed to read file"),
        "{}",
        err.message
    );
}

#[tokio::test]
async fn edit_and_write_tools_modify_files_and_surface_errors() {
    let dir = workspace();
    let file = dir.path().join("alpha.rs").to_string_lossy().to_string();
    let edited = mcp(true, None)
        .edit(Parameters(EditToolInput {
            file_path: file.clone(),
            old_string: "needle()".into(),
            new_string: "haystack()".into(),
            replace_all: None,
            timeout_secs: None,
        }))
        .await
        .unwrap();
    assert!(text_of(&edited).contains("haystack"));
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("fn haystack() {}"));

    let err = mcp(true, None)
        .edit(Parameters(EditToolInput {
            file_path: file,
            old_string: "absent-text".into(),
            new_string: "x".into(),
            replace_all: None,
            timeout_secs: None,
        }))
        .await
        .unwrap_err();
    assert!(err.message.contains("Pattern not found"), "{}", err.message);

    let target = dir.path().join("out/new.txt").to_string_lossy().to_string();
    let written = mcp(true, None)
        .write(Parameters(WriteToolInput {
            file_path: target.clone(),
            content: "hello\nworld\n".into(),
            timeout_secs: None,
        }))
        .await
        .unwrap();
    assert!(text_of(&written).contains("new.txt"));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello\nworld\n");
}

#[tokio::test]
async fn execute_search_uses_server_response_when_endpoint_answers() {
    let app = Router::new().route(
        "/search",
        post(|| async {
            Json(SearchResponse {
                results: vec![server_result("remote.rs", 7)],
                total_found: 1,
                query_time_ms: 1.0,
                request_id: "req-1".into(),
            })
        }),
    );
    let endpoint = spawn_server(app).await;
    let dir = workspace();
    let request = SearchRequest {
        query: "needle".into(),
        limit: None,
        filters: None,
        ranking: None,
        timeout_ms: None,
    };
    let (response, warning) = mcp(false, Some(format!("{endpoint}/")))
        .execute_search(request, Some(&path_str(&dir)))
        .await
        .unwrap();
    assert!(warning.is_none());
    assert_eq!(response.request_id, "req-1");
    assert_eq!(
        response.results[0].metadata.file_path,
        PathBuf::from("remote.rs")
    );
}

#[tokio::test]
async fn execute_search_falls_back_to_local_scan_when_server_fails() {
    let app = Router::new().route(
        "/search",
        post(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
    );
    let failing = spawn_server(app).await;
    let dir = workspace();
    for endpoint in [failing, "http://127.0.0.1:1".to_string()] {
        let request = SearchRequest {
            query: "needle".into(),
            limit: Some(10),
            filters: None,
            ranking: None,
            timeout_ms: None,
        };
        let (response, warning) = mcp(false, Some(endpoint))
            .execute_search(request, Some(&path_str(&dir)))
            .await
            .unwrap();
        assert_eq!(response.total_found, 3);
        assert!(warning
            .unwrap()
            .starts_with("Server unavailable; using local scan."),);
    }
}

#[tokio::test]
async fn grep_prefixes_server_fallback_warning() {
    let dir = workspace();
    let text = text_of(
        &mcp(false, Some("http://127.0.0.1:1".into()))
            .grep(Parameters(grep_input("needle", &dir)))
            .await
            .unwrap(),
    );
    assert!(
        text.starts_with("Server unavailable; using local scan."),
        "{text}"
    );
    assert!(text.contains("Found 3 matches"), "{text}");
}

#[tokio::test]
async fn protocol_initialize_reports_server_identity() {
    let server = mcp(false, None);
    let reply = protocol::handle_mcp_request(
        &server,
        &server.tool_router,
        &json!({"jsonrpc": "2.0", "id": 9, "method": "initialize"}),
    )
    .await
    .unwrap();
    assert_eq!(reply["id"], 9);
    assert_eq!(reply["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(reply["result"]["serverInfo"]["name"], "ricegrep");
    assert_eq!(
        reply["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
}

#[tokio::test]
async fn protocol_tools_list_respects_all_tools_flag_and_adds_metadata() {
    let default = mcp(false, None);
    let reply = protocol::handle_mcp_request(
        &default,
        &default.tool_router,
        &json!({"id": 1, "method": "tools/list"}),
    )
    .await
    .unwrap();
    let names: Vec<&str> = reply["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 5, "{names:?}");
    assert!(!names.contains(&"rice_edit"));

    let all = mcp(true, None);
    let reply = protocol::handle_mcp_request(
        &all,
        &all.tool_router,
        &json!({"id": 2, "method": "tools/list"}),
    )
    .await
    .unwrap();
    let tools = reply["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 8);
    let edit = tools.iter().find(|t| t["name"] == "rice_edit").unwrap();
    assert_eq!(edit["title"], "File Editor");
    assert_eq!(edit["annotations"]["destructive"], true);
    assert_eq!(edit["annotations"]["safe"], false);
    let grep = tools.iter().find(|t| t["name"] == "rice_grep").unwrap();
    assert_eq!(grep["annotations"]["destructive"], false);
    assert!(grep["outputSchema"]["properties"].get("isError").is_some());
    let read = tools.iter().find(|t| t["name"] == "rice_read").unwrap();
    assert!(read["outputSchema"]["properties"].get("isError").is_none());
}

#[tokio::test]
async fn protocol_tools_call_dispatches_to_tool_and_rejects_unknown_method() {
    let dir = workspace();
    let server = mcp(true, None);
    let reply = protocol::handle_mcp_request(
        &server,
        &server.tool_router,
        &json!({"id": 5, "method": "tools/call", "params": {
            "name": "rice_grep",
            "arguments": {"pattern": "needle_two", "path": path_str(&dir)}
        }}),
    )
    .await
    .unwrap();
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("Found 1 matches"), "{text}");

    let unknown_tool = protocol::call_tool(&server, "rice_unknown", json!({}))
        .await
        .unwrap();
    assert_eq!(unknown_tool, json!([]));

    let bad_args = protocol::call_tool(&server, "rice_read", json!({"wrong": 1})).await;
    assert!(bad_args.is_err());

    let reply = protocol::handle_mcp_request(
        &server,
        &server.tool_router,
        &json!({"id": 6, "method": "resources/list"}),
    )
    .await
    .unwrap();
    assert_eq!(reply["error"]["code"], -32601);
    assert_eq!(reply["id"], 6);
}

#[tokio::test]
async fn call_tool_routes_every_tool_name() {
    let dir = workspace();
    let root = path_str(&dir);
    let server = mcp(true, None);
    let file = format!("{root}/alpha.rs");
    let cases = [
        ("rice_nl_search", json!({"query": "needle", "path": root})),
        (
            "rice_glob",
            json!({"pattern": format!("{root}/*.txt"), "path": root}),
        ),
        ("rice_list", json!({"path": root})),
        ("rice_read", json!({"path": file})),
        (
            "rice_edit",
            json!({"file_path": file, "old_string": "other", "new_string": "another", "replace_all": true}),
        ),
        (
            "rice_write",
            json!({"file_path": format!("{root}/w.txt"), "content": "x"}),
        ),
    ];
    for (name, args) in cases {
        let value = protocol::call_tool(&server, name, args).await.unwrap();
        assert!(value["content"].is_array(), "{name}: {value}");
    }
    assert!(std::fs::read_to_string(&file).unwrap().contains("another"));
    assert_eq!(
        std::fs::read_to_string(format!("{root}/w.txt")).unwrap(),
        "x"
    );
}

fn search_response(results: Vec<SearchResult>) -> SearchResponse {
    SearchResponse {
        total_found: results.len(),
        results,
        query_time_ms: 0.0,
        request_id: "r".into(),
    }
}

#[test]
fn format_lines_groups_by_file_and_marks_truncation() {
    let mut first = server_result("a.rs", 3);
    first.content = "alpha".into();
    let mut second = server_result("a.rs", 9);
    second.content = "beta".into();
    let mut third = server_result("b.rs", 1);
    third.content = "gamma".into();
    let response = search_response(vec![first, second, third]);

    let plain = response::format_search_lines(&response);
    assert_eq!(
        plain,
        "Found 3 matches\n\na.rs:\n  Line 3: alpha\n  Line 9: beta\n\nb.rs:\n  Line 1: gamma"
    );
    let truncated = response::format_search_lines_opencode_style(&response, true);
    assert!(truncated
        .ends_with("\n\n(Results are truncated. Consider using a more specific path or pattern.)"));
    assert_eq!(
        response::format_search_lines(&search_response(Vec::new())),
        "No files found"
    );
}

#[test]
fn format_lines_truncates_very_long_lines_on_a_char_boundary() {
    let mut hit = server_result("long.rs", 1);
    hit.content = format!("{}{}", "a".repeat(1999), "é".repeat(5));
    let text = response::format_search_lines(&search_response(vec![hit]));
    let line = text.lines().last().unwrap();
    assert!(line.starts_with("  Line 1: "));
    assert!(line.ends_with("..."));
    assert!(line.len() < 2100);
}

#[tokio::test]
async fn sort_results_orders_newest_file_first_then_by_line() {
    let dir = workspace();
    let old = dir.path().join("old.txt");
    let new = dir.path().join("new.txt");
    std::fs::write(&old, "x").unwrap();
    std::fs::write(&new, "x").unwrap();
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(past)
        .unwrap();

    let mut response = search_response(vec![
        server_result(old.to_str().unwrap(), 1),
        server_result(new.to_str().unwrap(), 5),
        server_result(new.to_str().unwrap(), 2),
        server_result("/does/not/exist.rs", 1),
    ]);
    response::sort_results_by_mtime(&mut response).await;
    let order: Vec<(String, u32)> = response
        .results
        .iter()
        .map(|r| {
            (
                Path::new(&r.metadata.file_path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_string(),
                r.metadata.start_line,
            )
        })
        .collect();
    assert_eq!(
        order,
        vec![
            ("new.txt".to_string(), 2),
            ("new.txt".to_string(), 5),
            ("old.txt".to_string(), 1),
            ("exist.rs".to_string(), 1),
        ]
    );
}

#[test]
fn response_helpers_expose_titles_annotations_and_schemas() {
    assert_eq!(
        response::tool_title("rice_nl_search"),
        "Natural Language Search"
    );
    assert_eq!(response::tool_title("grep"), "File Content Search");
    assert_eq!(response::tool_title("mystery"), "Ricegrep Tool");
    assert_eq!(
        response::tool_annotations("rice_write")["destructive"],
        true
    );
    assert_eq!(response::tool_annotations("rice_list")["safe"], true);
    assert!(
        response::tool_output_schema("grep")["properties"]["structured_content"]["properties"]
            .get("results")
            .is_some()
    );
    assert!(
        response::tool_output_schema("rice_read")["properties"]["structured_content"]
            .get("properties")
            .is_none()
    );
}

#[test]
fn local_search_matches_regex_literal_and_path_filters() {
    let dir = workspace();
    let request = |query: &str, limit| SearchRequest {
        query: query.into(),
        limit,
        filters: None,
        ranking: None,
        timeout_ms: None,
    };
    let regex =
        search::local_search_response(&request(r"needle\w*", None), dir.path(), None).unwrap();
    assert_eq!(regex.total_found, 3);
    assert!(regex.results.iter().all(|r| r.score == 1.0));
    assert_eq!(regex.results[0].highlights, vec![r"needle\w*".to_string()]);
    assert!(!regex.request_id.is_empty());

    let limited =
        search::local_search_response(&request("needle", Some(1)), dir.path(), None).unwrap();
    assert_eq!(limited.results.len(), 1);

    let substring_filter =
        search::local_search_response(&request("needle", None), dir.path(), Some("[alpha"))
            .unwrap();
    assert_eq!(
        substring_filter.total_found, 0,
        "invalid glob falls back to substring, no path contains '[alpha'"
    );

    let filtered =
        search::local_search_response(&request("needle", None), dir.path(), Some("*.rs")).unwrap();
    assert_eq!(filtered.total_found, 2);
    assert!(filtered
        .results
        .iter()
        .all(|r| r.metadata.file_path.extension().unwrap() == "rs"));
    assert!(filtered
        .results
        .iter()
        .all(|r| r.metadata.language == LanguageKind::Rust));
}

#[test]
fn matcher_builders_fall_back_for_invalid_patterns() {
    assert!(matches!(
        search::build_path_matcher(None),
        search::PathMatcher::Any
    ));
    assert!(matches!(
        search::build_path_matcher(Some("*.rs")),
        search::PathMatcher::Glob(_)
    ));
    assert!(matches!(
        search::build_path_matcher(Some("[bad")),
        search::PathMatcher::Substring(_)
    ));
    assert!(matches!(
        search::build_content_matcher("a+b"),
        search::ContentMatcher::Regex(_)
    ));
    assert!(matches!(
        search::build_content_matcher("(unclosed"),
        search::ContentMatcher::Literal(_)
    ));
}

#[tokio::test]
async fn server_search_request_reports_http_errors() {
    let app = Router::new().route("/search", post(|| async { StatusCode::BAD_GATEWAY }));
    let endpoint = spawn_server(app).await;
    let request = SearchRequest {
        query: "q".into(),
        limit: None,
        filters: None,
        ranking: None,
        timeout_ms: None,
    };
    let err = search::server_search_request(&endpoint, &request)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("502"), "{err}");

    let err = search::server_search_request("http://127.0.0.1:1", &request)
        .await
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("failed to send server search request"));
}

#[tokio::test]
async fn server_search_request_reports_malformed_json() {
    let app = Router::new().route("/search", post(|| async { "not json" }));
    let endpoint = spawn_server(app).await;
    let request = SearchRequest {
        query: "q".into(),
        limit: None,
        filters: None,
        ranking: None,
        timeout_ms: None,
    };
    let err = search::server_search_request(&endpoint, &request)
        .await
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("failed to parse server search response"));
}
