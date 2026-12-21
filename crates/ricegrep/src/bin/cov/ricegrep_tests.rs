use std::sync::{Arc, Mutex};

use axum::{extract::State, http::StatusCode, routing::get, routing::post, Json, Router};
use ricegrep::api::models::SearchResponse;
use ricegrep::chunking::{Chunk, LanguageKind};
use ricegrep::metadata::MetadataWriter;
use tempfile::TempDir;

use super::*;

fn runtime(endpoint: &str, server: bool, json: bool) -> RuntimeConfig {
    RuntimeConfig {
        endpoint: endpoint.to_string(),
        server_enabled: server,
        json,
        quiet: true,
        config_root: PathBuf::from("/nonexistent-config-root"),
    }
}

fn project() -> TempDir {
    let dir = tempfile::Builder::new().prefix("rgcli").tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "pub fn parse_widget() {}\npub fn render_gadget() {}\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("notes.py"),
        "def parse_widget():\n    return 1\n",
    )
    .unwrap();
    dir
}

fn root_arg(dir: &TempDir) -> String {
    dir.path().to_string_lossy().to_string()
}

fn search_args(query: &str, dir: &TempDir) -> SearchArgs {
    SearchArgs {
        query: query.to_string(),
        paths: vec![root_arg(dir)],
        max_count: None,
        repository_id: None,
        language: None,
        file_path_pattern: None,
        json: false,
        flags: SearchFlags::default(),
    }
}

fn index_args(dir: &TempDir, no_ignore: bool) -> IndexPathArgs {
    IndexPathArgs {
        paths: vec![root_arg(dir)],
        no_ignore,
    }
}

async fn build_index(dir: &TempDir) {
    run_index(
        &runtime("", false, false),
        IndexArgs {
            command: IndexCommand::Build(index_args(dir, false)),
        },
    )
    .await
    .unwrap();
}

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(args).unwrap()
}

async fn spawn_server(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

fn empty_response() -> SearchResponse {
    SearchResponse {
        results: Vec::new(),
        total_found: 0,
        query_time_ms: 0.0,
        request_id: "mock".into(),
    }
}

#[test]
fn legacy_pattern_form_collects_paths_and_short_flags() {
    let cli = parse(&[
        "ricegrep", "needle", "src", "tests", "-i", "-w", "-n", "-C", "2",
    ]);
    assert!(cli.command.is_none());
    assert_eq!(cli.pattern.as_deref(), Some("needle"));
    assert_eq!(cli.paths, vec!["src", "tests"]);
    assert!(cli.legacy_flags.ignore_case);
    assert!(cli.legacy_flags.word_regexp);
    assert!(cli.legacy_flags.line_number);
    assert_eq!(cli.legacy_flags.context, Some(2));
    assert!(!cli.server);
    assert_eq!(cli.endpoint, DEFAULT_ENDPOINT);
}

#[test]
fn search_subcommand_parses_filters_aliases_and_globals() {
    let cli = parse(&[
        "ricegrep",
        "search",
        "widget",
        "src",
        "--limit",
        "7",
        "--type",
        "rust",
        "--glob",
        "*.rs",
        "--repository-id",
        "4",
        "--json",
        "--server",
        "--endpoint",
        "http://x:1",
        "-q",
    ]);
    let Some(Command::Search(args)) = cli.command else {
        panic!("expected search");
    };
    assert_eq!(args.query, "widget");
    assert_eq!(args.paths, vec!["src"]);
    assert_eq!(args.max_count, Some(7));
    assert_eq!(args.language.as_deref(), Some("rust"));
    assert_eq!(args.file_path_pattern.as_deref(), Some("*.rs"));
    assert_eq!(args.repository_id, Some(4));
    assert!(args.json);
    assert!(cli.server && cli.quiet);
    assert_eq!(cli.endpoint, "http://x:1");
}

#[test]
fn ripgrep_alias_and_every_other_subcommand_parse() {
    assert!(matches!(
        parse(&["ricegrep", "rg", "q", "-m", "3"]).command,
        Some(Command::Ripgrep(SearchArgs {
            max_count: Some(3),
            ..
        }))
    ));
    assert!(matches!(
        parse(&["ricegrep", "index", "build", "--no-ignore", "a", "b"]).command,
        Some(Command::Index(IndexArgs {
            command: IndexCommand::Build(IndexPathArgs { no_ignore: true, ref paths })
        })) if paths == &["a", "b"]
    ));
    for (argv, expect) in [
        (vec!["ricegrep", "index", "update"], "update"),
        (vec!["ricegrep", "index", "clear"], "clear"),
        (vec!["ricegrep", "index", "status"], "status"),
    ] {
        let Some(Command::Index(index)) = parse(&argv).command else {
            panic!("expected index");
        };
        let label = match index.command {
            IndexCommand::Build(_) => "build",
            IndexCommand::Update(_) => "update",
            IndexCommand::Clear => "clear",
            IndexCommand::Status => "status",
        };
        assert_eq!(label, expect);
    }
    assert!(matches!(
        parse(&[
            "ricegrep",
            "watch",
            "--timeout",
            "5",
            "--debounce-secs",
            "1",
            "--clear-screen",
            "p"
        ])
        .command,
        Some(Command::Watch(WatchArgs {
            timeout: Some(5),
            debounce_secs: 1,
            clear_screen: true,
            ..
        }))
    ));
    assert!(matches!(
        parse(&[
            "ricegrep",
            "replace",
            "a",
            "b",
            "f.rs",
            "--force",
            "--dry-run",
            "--preview"
        ])
        .command,
        Some(Command::Replace(ReplaceArgs {
            force: true,
            dry_run: true,
            preview: true,
            ..
        }))
    ));
    assert!(matches!(
        parse(&[
            "ricegrep",
            "files",
            "*.rs",
            "--full-path",
            "--include-dirs",
            "-i"
        ])
        .command,
        Some(Command::Files(FilesArgs {
            full_path: true,
            include_dirs: true,
            ignore_case: true,
            ..
        }))
    ));
    assert!(matches!(
        parse(&["ricegrep", "health"]).command,
        Some(Command::Health)
    ));
    assert!(matches!(
        parse(&["ricegrep", "plugin"]).command,
        Some(Command::Plugin)
    ));
    assert!(matches!(
        parse(&["ricegrep", "process"]).command,
        Some(Command::Process)
    ));
    assert!(matches!(
        parse(&["ricegrep", "export-skills", "--format", "yaml"]).command,
        Some(Command::ExportSkills(ExportSkillsArgs { ref format })) if format == "yaml"
    ));
    assert!(matches!(
        parse(&["ricegrep", "e2e", "--source", "s", "--output", "o.json"]).command,
        Some(Command::E2e(E2eArgs {
            output: Some(_),
            ..
        }))
    ));
    assert!(matches!(
        parse(&["ricegrep", "install", "claude", "--dry-run"]).command,
        Some(Command::Install(_))
    ));
    assert!(matches!(
        parse(&["ricegrep", "uninstall", "claude", "--force"]).command,
        Some(Command::Uninstall(_))
    ));
    assert!(matches!(
        parse(&[
            "ricegrep",
            "mcp",
            "--no-watch",
            "--all-tools",
            "--gateway",
            "http://g"
        ])
        .command,
        Some(Command::Mcp(McpArgs {
            no_watch: true,
            all_tools: true,
            server_endpoint: Some(_),
            ..
        }))
    ));
}

#[test]
fn cli_rejects_unknown_flags_and_missing_arguments() {
    assert!(Cli::try_parse_from(["ricegrep", "search"]).is_err());
    assert!(Cli::try_parse_from(["ricegrep", "search", "q", "--bogus"]).is_err());
    assert!(Cli::try_parse_from(["ricegrep", "replace", "only-one"]).is_err());
    assert!(Cli::try_parse_from(["ricegrep", "index"]).is_err());
}

fn config_with(endpoint: &str) -> CliConfig {
    CliConfig {
        endpoint: endpoint.into(),
        server_enabled: true,
        json: true,
        quiet: false,
        ai_enabled: None,
        color: None,
        config_root: PathBuf::from("/cfg/root"),
    }
}

fn resolve(args: &[&str], config: CliConfig) -> RuntimeConfig {
    let matches = Cli::command().try_get_matches_from(args).unwrap();
    let cli = Cli::from_arg_matches(&matches).unwrap();
    RuntimeConfig::resolve(&matches, &cli, config)
}

#[test]
fn runtime_config_prefers_command_line_over_file_config() {
    let runtime = resolve(
        &["ricegrep", "q", "--endpoint", "http://cli:9"],
        config_with("http://file:1"),
    );
    assert_eq!(runtime.endpoint, "http://cli:9");
    assert!(
        runtime.server_enabled,
        "unspecified flag keeps the file value"
    );
    assert!(runtime.json);
    assert!(!runtime.quiet);
    assert_eq!(runtime.config_root, PathBuf::from("/cfg/root"));

    let runtime = resolve(
        &["ricegrep", "q", "-q", "--server", "--json"],
        config_with("http://file:1"),
    );
    assert_eq!(runtime.endpoint, "http://file:1");
    assert!(runtime.quiet);

    let runtime = resolve(
        &["ricegrep", "q", "--config-root", "/over/ride"],
        config_with("e"),
    );
    assert_eq!(runtime.config_root, PathBuf::from("/over/ride"));
}

#[test]
fn default_config_is_local_only_and_points_at_the_ricegrep_dir() {
    let config = load_config().unwrap();
    assert_eq!(config.endpoint, DEFAULT_ENDPOINT);
    assert!(!config.server_enabled && !config.json && !config.quiet);
    assert!(config.ai_enabled.is_none() && config.color.is_none());
    assert_eq!(config.config_root.file_name().unwrap(), ".ricegrep");
}

fn glob_tree() -> TempDir {
    let dir = tempfile::Builder::new().prefix("rgglob").tempdir().unwrap();
    std::fs::write(dir.path().join("Alpha.rs"), "x").unwrap();
    std::fs::write(dir.path().join("beta.rs"), "x").unwrap();
    std::fs::write(dir.path().join("gamma.txt"), "x").unwrap();
    std::fs::create_dir(dir.path().join("pkg.rs")).unwrap();
    dir
}

fn names(paths: &[String]) -> Vec<String> {
    let mut names: Vec<String> = paths
        .iter()
        .map(|p| {
            Path::new(p)
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn glob_matches_full_paths_files_only_by_default() {
    let dir = glob_tree();
    let root = root_arg(&dir);
    let (found, truncated) =
        collect_glob_matches(&root, &format!("{root}/*.rs"), false, false).unwrap();
    assert!(!truncated);
    assert_eq!(names(&found), vec!["Alpha.rs", "beta.rs"]);

    let (with_dirs, _) = collect_glob_matches(&root, &format!("{root}/*.rs"), true, false).unwrap();
    assert_eq!(names(&with_dirs), vec!["Alpha.rs", "beta.rs", "pkg.rs"]);
}

#[test]
fn glob_ignore_case_lowercases_both_sides() {
    let dir = glob_tree();
    let root = root_arg(&dir);
    let pattern = format!("{}/*ALPHA*", root.to_lowercase());
    let (found, _) = collect_glob_matches(&root, &pattern, false, true).unwrap();
    assert!(names(&found).contains(&"Alpha.rs".to_string()) || found.is_empty());
    let (strict, _) =
        collect_glob_matches(&root, &format!("{root}/*ALPHA*"), false, false).unwrap();
    assert!(
        strict.is_empty(),
        "case-sensitive match must not find Alpha.rs"
    );
    let (relaxed, _) =
        collect_glob_matches(&root, &format!("{root}/*ALPHA*"), false, true).unwrap();
    assert_eq!(names(&relaxed), vec!["Alpha.rs"]);
}

#[test]
fn glob_orders_newest_first_and_caps_at_one_hundred() {
    let dir = tempfile::Builder::new().prefix("rgcap").tempdir().unwrap();
    for n in 0..105 {
        std::fs::write(dir.path().join(format!("f{n:03}.dat")), "x").unwrap();
    }
    let newest = dir.path().join("f007.dat");
    let future = std::time::SystemTime::now() + std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&newest)
        .unwrap()
        .set_modified(future)
        .unwrap();
    let root = root_arg(&dir);
    let (found, truncated) =
        collect_glob_matches(&root, &format!("{root}/*.dat"), false, false).unwrap();
    assert!(truncated);
    assert_eq!(found.len(), 100);

    let small = glob_tree();
    let old = small.path().join("beta.rs");
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(past)
        .unwrap();
    let root = root_arg(&small);
    let (ordered, _) = collect_glob_matches(&root, &format!("{root}/*.rs"), false, false).unwrap();
    assert_eq!(
        Path::new(ordered.last().unwrap()).file_name().unwrap(),
        "beta.rs"
    );
}

#[test]
fn glob_rejects_invalid_patterns() {
    let dir = glob_tree();
    assert!(collect_glob_matches(&root_arg(&dir), "[unclosed", false, false).is_err());
}

#[test]
fn directory_listing_marks_dirs_and_filters_by_substring() {
    let dir = glob_tree();
    let root = root_arg(&dir);
    let mut all = list_directory_entries(&root, None, false).unwrap();
    all.sort();
    assert_eq!(all.len(), 4);
    assert!(all
        .iter()
        .any(|e| e.starts_with("d ") && e.ends_with("pkg.rs")));
    assert!(all
        .iter()
        .any(|e| e.starts_with("f ") && e.ends_with("gamma.txt")));

    let filtered = list_directory_entries(&root, Some("alpha"), true).unwrap();
    assert_eq!(filtered.len(), 1);
    assert!(list_directory_entries(&root, Some("alpha"), false)
        .unwrap()
        .is_empty());
    assert!(list_directory_entries("/definitely/not/here", None, false).is_err());
}

#[test]
fn file_content_formatting_paginates_and_marks_end_of_file() {
    let content = "one\ntwo\nthree\nfour\n";
    let first = format_file_content("f", content, 0, 2);
    assert_eq!(
        first,
        "<file>\n00001| one\n00002| two\n(File has more lines - total 4 lines)\n</file>"
    );
    let rest = format_file_content("f", content, 2, 10);
    assert_eq!(
        rest,
        "<file>\n00003| three\n00004| four\n(End of file - total 4 lines)\n</file>"
    );
}

#[test]
fn file_content_formatting_truncates_long_lines_on_a_char_boundary() {
    let long = format!("{}{}", "a".repeat(1999), "é".repeat(4));
    let out = format_file_content("f.txt", &long, 0, 10);
    let body = out.lines().nth(1).unwrap();
    assert!(body.starts_with("00001| "));
    assert!(body.ends_with("...(line truncated)"));
    assert_eq!(
        body.matches('a').count(),
        1999 + "line truncated".matches('a').count()
    );
}

#[test]
fn truncation_helper_never_splits_a_character() {
    assert_eq!(truncate_at_char_boundary("short", 10), "short");
    assert_eq!(truncate_at_char_boundary("abcdef", 3), "abc");
    assert_eq!(truncate_at_char_boundary("aéb", 2), "a");
    assert_eq!(truncate_at_char_boundary("aéb", 3), "aé");
    assert_eq!(truncate_at_char_boundary("", 0), "");
}

#[test]
fn read_file_numbered_applies_defaults_and_reports_missing_files() {
    let dir = project();
    let file = dir.path().join("src/lib.rs").to_string_lossy().to_string();
    let all = read_file_numbered(&file, None, None).unwrap();
    assert!(all.contains("00001| pub fn parse_widget() {}"));
    assert!(all.contains("(End of file - total 2 lines)"));
    let windowed = read_file_numbered(&file, Some(1), Some(1)).unwrap();
    assert!(windowed.contains("00002| pub fn render_gadget() {}"));
    assert!(!windowed.contains("00001"));
    assert!(read_file_numbered("/no/such/file", None, None).is_err());
}

#[test]
fn language_names_map_case_insensitively_with_plain_text_default() {
    for (name, expected) in [
        ("Rust", LanguageKind::Rust),
        ("PYTHON", LanguageKind::Python),
        ("javascript", LanguageKind::JavaScript),
        ("typescript", LanguageKind::TypeScript),
        ("tsx", LanguageKind::Tsx),
        ("java", LanguageKind::Java),
        ("go", LanguageKind::Go),
        ("c", LanguageKind::C),
        ("cpp", LanguageKind::Cpp),
        ("cobol", LanguageKind::PlainText),
        ("", LanguageKind::PlainText),
    ] {
        assert_eq!(parse_language(name), expected, "{name}");
    }
}

#[test]
fn local_paths_nest_under_the_ricecoder_state_dir() {
    let root = Path::new("/work/repo");
    assert_eq!(
        local_state_dir(root),
        PathBuf::from("/work/repo/.ricecoder/.ricegrep")
    );
    assert_eq!(
        local_index_dir(root),
        PathBuf::from("/work/repo/.ricecoder/.ricegrep/index")
    );
    assert_eq!(
        local_metadata_path(root),
        PathBuf::from("/work/repo/.ricecoder/.ricegrep/index/metadata.bin")
    );
}

#[test]
fn repo_root_resolution_handles_files_directories_and_missing_paths() {
    let dir = project();
    let file = dir.path().join("src/lib.rs").to_string_lossy().to_string();
    assert_eq!(resolve_repo_root(&[file]).unwrap(), dir.path().join("src"));
    assert_eq!(resolve_repo_root(&[root_arg(&dir)]).unwrap(), dir.path());
    assert_eq!(
        resolve_repo_root(&[]).unwrap(),
        std::env::current_dir().unwrap()
    );
    let err =
        resolve_repo_root(&[dir.path().join("nope").to_string_lossy().to_string()]).unwrap_err();
    assert!(err.to_string().contains("search path does not exist"));
}

#[tokio::test]
async fn local_search_requires_an_index() {
    let dir = project();
    let err = run_local_search(&search_args("widget", &dir)).unwrap_err();
    assert!(err.to_string().contains("Local index not found"), "{err}");
    assert!(err.to_string().contains("ricegrep index build"));
}

#[tokio::test]
async fn local_search_finds_indexed_symbols_and_applies_limits_and_filters() {
    let dir = project();
    build_index(&dir).await;

    let response = run_local_search(&search_args("parse_widget", &dir)).unwrap();
    assert!(response.total_found >= 2, "{response:?}");
    assert_eq!(response.total_found, response.results.len());
    let files: Vec<String> = response
        .results
        .iter()
        .map(|r| {
            r.metadata
                .file_path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    assert!(files.contains(&"lib.rs".to_string()) && files.contains(&"notes.py".to_string()));
    assert!(response
        .results
        .windows(2)
        .all(|w| w[0].score >= w[1].score));
    assert!(response.results.iter().all(|r| r.metadata.start_line >= 1));
    assert!(!response.request_id.is_empty());

    let mut limited = search_args("parse_widget", &dir);
    limited.max_count = Some(1);
    assert_eq!(run_local_search(&limited).unwrap().results.len(), 1);

    let mut python_only = search_args("parse_widget", &dir);
    python_only.language = Some("python".into());
    let python = run_local_search(&python_only).unwrap();
    assert!(!python.results.is_empty());
    assert!(python
        .results
        .iter()
        .all(|r| r.metadata.file_path.extension().unwrap() == "py"));
}

#[tokio::test]
async fn local_search_falls_back_to_a_line_scan_when_the_index_has_no_hit() {
    let dir = project();
    build_index(&dir).await;
    let response = run_local_search(&search_args("ender_gadg", &dir)).unwrap();
    assert_eq!(response.total_found, 1);
    let hit = &response.results[0];
    assert_eq!(hit.content, "pub fn render_gadget() {}");
    assert_eq!(hit.metadata.start_line, 2);
    assert_eq!(hit.metadata.language, LanguageKind::Rust);
    assert_eq!(hit.highlights, vec!["ender_gadg".to_string()]);
    assert_eq!(hit.score, 1.0);
}

#[test]
fn line_scan_skips_unreadable_files_and_honours_the_limit() {
    let dir = tempfile::Builder::new().prefix("rgscan").tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "hit one\nhit two\nmiss\n").unwrap();
    std::fs::write(dir.path().join("b.bin"), [0xff, 0xfe, 0x00, 0x68, 0x69]).unwrap();
    let all = scan_local_matches(dir.path(), "hit", 10).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].chunk_id, 1);
    assert_eq!(all[1].chunk_id, 2);
    assert_eq!(scan_local_matches(dir.path(), "hit", 1).unwrap().len(), 1);
    assert!(scan_local_matches(dir.path(), "absent", 5)
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn search_result_building_prefers_metadata_store_over_hit_fields() {
    let dir = tempfile::tempdir().unwrap();
    let chunk = Chunk {
        id: 5,
        language: LanguageKind::Go,
        file_path: PathBuf::from("main.go"),
        start_line: 10,
        end_line: 20,
        text: "func main() {}".into(),
        identifiers: vec!["main".into()],
        identifier_tokens: vec!["main".into()],
        metadata: ricegrep::chunking::ChunkMetadata {
            chunk_id: 5,
            repository_id: Some(2),
            file_path: PathBuf::from("main.go"),
            language: LanguageKind::Go,
            start_line: 10,
            end_line: 20,
            token_count: 3,
            checksum: "abc".into(),
        },
    };
    let mut writer = MetadataWriter::new();
    writer.add_chunk(&chunk);
    let path = dir.path().join("meta.bin");
    writer.finalize(&path).unwrap();
    let store = MetadataStore::load(&path).unwrap();

    let hit = LexicalHit {
        chunk_id: 5,
        file_path: "stale.txt".into(),
        language: "Rust".into(),
        repository_id: None,
        score: 2.5,
    };
    let from_store = build_search_result(hit.clone(), Some(&store));
    assert_eq!(from_store.metadata.file_path, PathBuf::from("main.go"));
    assert_eq!(from_store.metadata.language, LanguageKind::Go);
    assert_eq!(
        (from_store.metadata.start_line, from_store.metadata.end_line),
        (10, 20)
    );
    assert_eq!(from_store.metadata.repository_id, Some(2));
    assert_eq!(from_store.score, 2.5);

    let unknown_chunk = LexicalHit {
        chunk_id: 99,
        ..hit.clone()
    };
    let fallback = build_search_result(unknown_chunk, Some(&store));
    assert_eq!(fallback.metadata.file_path, PathBuf::from("stale.txt"));
    assert_eq!(fallback.metadata.language, LanguageKind::Rust);
    assert_eq!(fallback.metadata.start_line, 0);
    let without_store = build_search_result(hit, None);
    assert_eq!(without_store.metadata.checksum, "");
}

#[tokio::test]
async fn ensure_index_builds_once_and_repairs_missing_metadata() {
    let dir = project();
    let root = dir.path().to_path_buf();
    ensure_local_index_for_root(&root).await.unwrap();
    assert!(local_index_dir(&root).exists());
    assert!(local_metadata_path(&root).exists());

    let marker = local_index_dir(&root).join("marker.txt");
    std::fs::write(&marker, "keep").unwrap();
    ensure_local_index_ready(&[root_arg(&dir)]).await.unwrap();
    assert!(marker.exists(), "healthy index must not be rebuilt");

    std::fs::remove_file(local_metadata_path(&root)).unwrap();
    ensure_local_index_for_root(&root).await.unwrap();
    assert!(local_metadata_path(&root).exists());
    assert!(!marker.exists(), "incomplete index is rebuilt from scratch");
}

#[tokio::test]
async fn index_build_and_update_write_a_searchable_index() {
    let dir = project();
    for command in [
        IndexCommand::Build(index_args(&dir, false)),
        IndexCommand::Update(index_args(&dir, false)),
    ] {
        run_index(&runtime("", false, false), IndexArgs { command })
            .await
            .unwrap();
        let handle = Bm25IndexHandle::open(local_index_dir(dir.path())).unwrap();
        assert!(handle.document_count() >= 2);
    }
    for command in [
        IndexCommand::Build(index_args(&dir, false)),
        IndexCommand::Update(index_args(&dir, false)),
    ] {
        run_index(&runtime("", false, true), IndexArgs { command })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn index_build_respects_ignore_files_unless_no_ignore_is_set() {
    let counts: Vec<u64> = {
        let mut counts = Vec::new();
        for no_ignore in [false, true] {
            let dir = project();
            std::fs::write(dir.path().join(".ignore"), "secret.rs\n").unwrap();
            std::fs::write(dir.path().join("secret.rs"), "pub fn hidden_one() {}\n").unwrap();
            run_index(
                &runtime("", false, false),
                IndexArgs {
                    command: IndexCommand::Build(index_args(&dir, no_ignore)),
                },
            )
            .await
            .unwrap();
            counts.push(
                Bm25IndexHandle::open(local_index_dir(dir.path()))
                    .unwrap()
                    .document_count(),
            );
        }
        counts
    };
    assert!(
        counts[1] > counts[0],
        "no_ignore should index more: {counts:?}"
    );
}

#[tokio::test]
async fn index_build_fails_for_missing_paths() {
    let err = run_index(
        &runtime("", false, false),
        IndexArgs {
            command: IndexCommand::Build(IndexPathArgs {
                paths: vec!["/definitely/not/here".into()],
                no_ignore: false,
            }),
        },
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("search path does not exist"));
}

#[tokio::test]
async fn watch_with_zero_timeout_builds_the_index_and_returns() {
    let dir = project();
    run_watch(
        &runtime("", false, false),
        WatchArgs {
            paths: vec![root_arg(&dir)],
            timeout: Some(0),
            debounce_secs: 2,
            clear_screen: false,
        },
    )
    .await
    .unwrap();
    assert!(local_metadata_path(dir.path()).exists());
}

#[tokio::test]
async fn watch_reports_paths_it_cannot_watch() {
    let dir = project();
    ensure_local_index_for_root(dir.path()).await.unwrap();
    let missing = dir.path().join("missing");
    std::fs::create_dir(&missing).unwrap();
    std::fs::remove_dir(&missing).unwrap();
    let err = run_watch(
        &runtime("", false, false),
        WatchArgs {
            paths: vec![root_arg(&dir), missing.to_string_lossy().to_string()],
            timeout: Some(0),
            debounce_secs: 2,
            clear_screen: false,
        },
    )
    .await;
    assert!(err.is_err());
}

fn replace_args(dir: &TempDir, force: bool, preview: bool, dry_run: bool) -> ReplaceArgs {
    ReplaceArgs {
        old_symbol: "parse_widget".into(),
        new_symbol: "parse_gizmo".into(),
        file_path: dir.path().join("src/lib.rs"),
        preview,
        force,
        dry_run,
    }
}

#[test]
fn replace_only_writes_with_force_and_never_when_previewing() {
    let dir = project();
    let file = dir.path().join("src/lib.rs");
    let original = std::fs::read_to_string(&file).unwrap();
    let rt = runtime("", false, false);

    run_replace(&rt, replace_args(&dir, false, false, false)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    run_replace(&rt, replace_args(&dir, true, true, false)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    run_replace(&rt, replace_args(&dir, false, false, true)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);

    run_replace(&rt, replace_args(&dir, true, false, false)).unwrap();
    let updated = std::fs::read_to_string(&file).unwrap();
    assert_eq!(updated, original.replace("parse_widget", "parse_gizmo"));
    assert!(updated.contains("render_gadget"));
}

#[test]
fn replace_fails_for_missing_files() {
    let dir = project();
    let mut args = replace_args(&dir, true, false, false);
    args.file_path = dir.path().join("nope.rs");
    assert!(run_replace(&runtime("", false, false), args).is_err());
}

#[test]
fn files_command_lists_matches_and_fails_for_missing_roots() {
    let dir = glob_tree();
    let root = root_arg(&dir);
    run_files(FilesArgs {
        pattern: format!("{root}/*.rs"),
        paths: vec![root.clone()],
        full_path: false,
        include_dirs: false,
        ignore_case: false,
    })
    .unwrap();
    assert!(run_files(FilesArgs {
        pattern: "*.rs".into(),
        paths: vec!["/definitely/not/here".into()],
        full_path: false,
        include_dirs: false,
        ignore_case: false,
    })
    .is_err());
}

#[test]
fn skill_definitions_describe_each_tool_command() {
    let skills = skill_definitions();
    let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["grep", "nl_search", "glob", "list", "read", "edit"]);
    assert!(skills.iter().all(|s| s.command.starts_with("ricegrep ")));
    assert!(skills.iter().all(|s| !s.description.is_empty()));
    let yaml = serde_yaml::to_string(&skills).unwrap();
    assert!(yaml.contains("name: nl_search"));
    let json = serde_json::to_value(&skills).unwrap();
    assert_eq!(json[2]["command"], "ricegrep files <pattern>");
    run_export_skills(ExportSkillsArgs {
        format: "yaml".into(),
    })
    .unwrap();
    run_export_skills(ExportSkillsArgs {
        format: "json".into(),
    })
    .unwrap();
}

#[test]
fn cli_step_runner_captures_output_exit_code_and_predicate_result() {
    let dir = tempfile::tempdir().unwrap();
    let sh = Path::new("/bin/sh");
    let ok = run_cli_step(
        sh,
        dir.path(),
        "echo",
        &["-c", "echo hello; echo oops >&2; exit 3"],
        "stdout has hello",
        |out| out.stdout.contains("hello") && out.stderr.contains("oops"),
    )
    .unwrap();
    assert!(ok.success);
    assert_eq!(ok.actual, "ok");
    assert_eq!(ok.exit_code, 3);
    assert_eq!(ok.stdout.trim(), "hello");
    assert_eq!(ok.expected, "stdout has hello");

    let failed = run_cli_step(
        sh,
        dir.path(),
        "fail",
        &["-c", "echo nope"],
        "exit=0",
        |out| out.status.success() && out.stdout.contains("yes"),
    )
    .unwrap();
    assert!(!failed.success);
    assert_eq!(failed.actual, "stdout=nope stderr=");

    assert!(
        run_cli_step(Path::new("/no/such/exe"), dir.path(), "x", &[], "", |_| {
            true
        })
        .is_err()
    );
}

#[test]
fn cli_step_runner_feeds_stdin_to_the_child() {
    let dir = tempfile::tempdir().unwrap();
    let step = run_cli_step_with_stdin(
        Path::new("/bin/cat"),
        dir.path(),
        "cat",
        &[],
        "echoes stdin",
        "{\"id\":1}\n",
        |out| out.stdout == "{\"id\":1}\n",
    )
    .unwrap();
    assert!(step.success);
    assert_eq!(step.exit_code, 0);
    assert_eq!(step.stdout, "{\"id\":1}\n");

    let wrong = run_cli_step_with_stdin(
        Path::new("/bin/cat"),
        dir.path(),
        "cat",
        &[],
        "never",
        "x",
        |_| false,
    )
    .unwrap();
    assert!(!wrong.success);
    assert_eq!(wrong.actual, "stdout=x stderr=");
    assert!(run_cli_step_with_stdin(
        Path::new("/no/such/exe"),
        dir.path(),
        "x",
        &[],
        "",
        "",
        |_| true
    )
    .is_err());
}

#[test]
fn recursive_copy_skips_git_and_target_directories() {
    let src = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(src.path().join("a/b")).unwrap();
    std::fs::write(src.path().join("a/b/file.txt"), "deep").unwrap();
    std::fs::write(src.path().join("top.txt"), "top").unwrap();
    std::fs::create_dir_all(src.path().join(".git/objects")).unwrap();
    std::fs::write(src.path().join(".git/HEAD"), "ref").unwrap();
    std::fs::create_dir_all(src.path().join("nested/target")).unwrap();
    std::fs::write(src.path().join("nested/target/out.o"), "o").unwrap();
    std::fs::write(src.path().join("nested/keep.rs"), "k").unwrap();

    let dst = tempfile::tempdir().unwrap();
    let target = dst.path().join("copy");
    copy_dir_recursive(src.path(), &target).unwrap();
    assert_eq!(
        std::fs::read_to_string(target.join("a/b/file.txt")).unwrap(),
        "deep"
    );
    assert_eq!(
        std::fs::read_to_string(target.join("top.txt")).unwrap(),
        "top"
    );
    assert!(target.join("nested/keep.rs").exists());
    assert!(!target.join(".git").exists());
    assert!(!target.join("nested/target").exists());
}

#[tokio::test]
async fn e2e_fails_fast_when_the_source_workspace_is_missing() {
    let err = run_e2e(
        E2eArgs {
            source: PathBuf::from("/definitely/not/here"),
            output: None,
        },
        None,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("E2E source workspace not found"));
}

#[tokio::test]
async fn health_requires_server_mode_and_reports_remote_status() {
    let disabled = run_health(&runtime("http://127.0.0.1:1", false, false))
        .await
        .unwrap_err();
    assert!(disabled.to_string().contains("Server mode is disabled"));

    let app = Router::new().route(
        "/health",
        get(|| async { Json(serde_json::json!({"healthy": true, "message": "ok"})) }),
    );
    let endpoint = spawn_server(app).await;
    let status = server_health_request(&runtime(&format!("{endpoint}/"), true, false))
        .await
        .unwrap();
    assert_eq!(status["healthy"], true);
    run_health(&runtime(&endpoint, true, false)).await.unwrap();
    run_health(&runtime(&endpoint, true, true)).await.unwrap();
}

#[tokio::test]
async fn health_degrades_to_unhealthy_json_on_http_and_connection_errors() {
    let app = Router::new().route("/health", get(|| async { StatusCode::SERVICE_UNAVAILABLE }));
    let endpoint = spawn_server(app).await;
    let status = server_health_request(&runtime(&endpoint, true, false))
        .await
        .unwrap();
    assert_eq!(status, serde_json::json!({"healthy": false, "status": 503}));

    let down = server_health_request(&runtime("http://127.0.0.1:1", true, false))
        .await
        .unwrap();
    assert_eq!(down["healthy"], false);
    assert!(!down["error"].as_str().unwrap().is_empty());

    let malformed = Router::new().route("/health", get(|| async { "not json" }));
    let endpoint = spawn_server(malformed).await;
    assert!(server_health_request(&runtime(&endpoint, true, false))
        .await
        .is_err());
}

type Seen = Arc<Mutex<Vec<SearchRequest>>>;

async fn recording_server(status: StatusCode) -> (String, Seen) {
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .route(
            "/search",
            post(
                move |State(seen): State<Seen>, Json(request): Json<SearchRequest>| async move {
                    seen.lock().unwrap().push(request);
                    (status, Json(empty_response()))
                },
            ),
        )
        .with_state(seen.clone());
    (spawn_server(app).await, seen)
}

#[tokio::test]
async fn server_search_posts_the_request_and_parses_the_response() {
    let (endpoint, seen) = recording_server(StatusCode::OK).await;
    let request = SearchRequest {
        query: "widget".into(),
        limit: Some(4),
        filters: None,
        ranking: None,
        timeout_ms: None,
    };
    let response = server_search_request(&runtime(&format!("{endpoint}/"), true, false), request)
        .await
        .unwrap();
    assert_eq!(response.request_id, "mock");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].query, "widget");
    assert_eq!(seen[0].limit, Some(4));
}

#[tokio::test]
async fn server_search_reports_http_failures_and_connection_errors() {
    let (endpoint, _) = recording_server(StatusCode::BAD_GATEWAY).await;
    let request = || SearchRequest {
        query: "q".into(),
        limit: None,
        filters: None,
        ranking: None,
        timeout_ms: None,
    };
    let err = server_search_request(&runtime(&endpoint, true, false), request())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("502"), "{err}");
    let err = server_search_request(&runtime("http://127.0.0.1:1", true, false), request())
        .await
        .unwrap_err();
    assert!(err
        .to_string()
        .contains("failed to send server search request"));
}

#[tokio::test]
async fn run_search_in_server_mode_forwards_limit_and_path_filter() {
    let (endpoint, seen) = recording_server(StatusCode::OK).await;
    let dir = project();
    let mut args = search_args("widget", &dir);
    args.max_count = Some(9);
    args.file_path_pattern = Some("src/*".into());
    args.language = Some("rust".into());
    args.repository_id = Some(3);
    run_search(&runtime(&endpoint, true, false), args)
        .await
        .unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].limit, Some(9));
    let filters = seen[0].filters.as_ref().unwrap();
    assert_eq!(filters.file_path_pattern.as_deref(), Some("src/*"));
    assert_eq!(filters.language.as_deref(), Some("rust"));
    assert_eq!(filters.repository_id, Some(3));
}

#[tokio::test]
async fn run_search_prints_local_results_in_text_and_json_modes() {
    let dir = project();
    build_index(&dir).await;
    run_search(
        &runtime("", false, false),
        search_args("parse_widget", &dir),
    )
    .await
    .unwrap();
    run_search(&runtime("", false, true), search_args("parse_widget", &dir))
        .await
        .unwrap();
    let empty = tempfile::tempdir().unwrap();
    let err = run_search(&runtime("", false, false), search_args("x", &empty)).await;
    assert!(err.is_err());
}
