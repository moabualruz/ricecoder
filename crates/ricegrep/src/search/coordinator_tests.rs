use std::sync::Mutex;

use anyhow::Result;
use async_trait::async_trait;
use tempfile::NamedTempFile;

use super::*;
use crate::{
    chunking::Chunk,
    metadata::MetadataWriter,
    vector::{
        fallback::{FallbackArtifacts, FallbackEngine, FallbackWeights, PmiGraph},
        qdrant::{VectorHit, VectorSearchBackend},
        search::EmbeddingProvider,
    },
};

struct Embedding(usize);

impl EmbeddingProvider for Embedding {
    fn dimension(&self) -> usize {
        self.0
    }

    fn embed_text(&self, _text: &str) -> Result<Vec<f32>> {
        Ok(vec![0.25; self.0])
    }
}

#[derive(Default)]
struct Recording {
    dimension: usize,
    hits: Vec<VectorHit>,
    seen: Mutex<Vec<(usize, Option<VectorFilters>)>>,
}

#[async_trait]
impl VectorSearchBackend for Arc<Recording> {
    fn dimension(&self) -> usize {
        self.dimension
    }

    async fn search_vectors(
        &self,
        _vector: Vec<f32>,
        limit: usize,
        filters: Option<VectorFilters>,
    ) -> Result<Vec<VectorHit>> {
        self.seen.lock().unwrap().push((limit, filters));
        Ok(self.hits.iter().take(limit).cloned().collect())
    }
}

fn hit(id: u64, score: f32, language: &str, repo: Option<u32>) -> VectorHit {
    VectorHit {
        chunk_id: id,
        score,
        file_path: format!("src/f{id}.rs"),
        language: language.into(),
        repository_id: repo,
    }
}

fn chunk(id: u64) -> Chunk {
    let metadata = ChunkMetadata {
        chunk_id: id,
        repository_id: Some(1),
        file_path: PathBuf::from(format!("stored_{id}.rs")),
        language: LanguageKind::Rust,
        start_line: 3,
        end_line: 9,
        token_count: 4,
        checksum: format!("sum-{id}"),
    };
    Chunk {
        id,
        language: LanguageKind::Rust,
        file_path: metadata.file_path.clone(),
        start_line: 3,
        end_line: 9,
        text: "fn f() {}".into(),
        identifiers: vec!["f".into()],
        identifier_tokens: vec!["f".into()],
        metadata,
    }
}

fn coordinator(
    backend: Arc<Recording>,
    stored: &[u64],
    parser_limit: usize,
    default_limit: usize,
) -> (SearchCoordinator, NamedTempFile) {
    let mut writer = MetadataWriter::new();
    for id in stored {
        writer.add_chunk(&chunk(*id));
    }
    let file = NamedTempFile::new().unwrap();
    writer.finalize(file.path()).unwrap();
    let store = Arc::new(MetadataStore::load(file.path()).unwrap());
    let artifacts = Arc::new(FallbackArtifacts::new(Arc::new(PmiGraph::default())));
    let engine = Arc::new(HybridQueryEngine::new(
        Arc::new(Embedding(backend.dimension)),
        Arc::new(backend),
        Arc::new(FallbackEngine::new(
            artifacts.clone(),
            FallbackWeights::default(),
        )),
        artifacts,
    ));
    (
        SearchCoordinator::new(
            QueryParser::new(parser_limit),
            IntentClassifier::with_defaults(),
            QueryEnricher::new(),
            engine,
            store,
            default_limit,
        ),
        file,
    )
}

fn request(query: &str) -> SearchRequest {
    SearchRequest {
        query: query.into(),
        limit: None,
        filters: None,
        ranking: None,
        timeout_ms: None,
    }
}

fn inline(field: &str, value: &str) -> QueryFilter {
    QueryFilter {
        field: field.into(),
        value: value.into(),
    }
}

#[test]
fn merge_filters_is_none_without_any_constraint() {
    assert!(SearchCoordinator::merge_filters(None, &[]).is_none());
    assert!(SearchCoordinator::merge_filters(Some(&ApiFilters::default()), &[]).is_none());
    assert!(SearchCoordinator::merge_filters(None, &[inline("unknown", "x")]).is_none());
    assert!(
        SearchCoordinator::merge_filters(None, &[inline("repo", "not-a-number")]).is_none(),
        "non numeric repo ids cannot constrain the search"
    );
}

#[test]
fn merge_filters_copies_api_filters() {
    let api = ApiFilters {
        repository_id: Some(9),
        language: Some("go".into()),
        file_path_pattern: Some("cmd/".into()),
    };
    let merged = SearchCoordinator::merge_filters(Some(&api), &[]).unwrap();
    assert_eq!(merged.repository_id, Some(9));
    assert_eq!(merged.language.as_deref(), Some("go"));
    assert_eq!(merged.file_path_pattern.as_deref(), Some("cmd/"));
}

#[test]
fn inline_filters_override_api_filters_and_accept_aliases() {
    let api = ApiFilters {
        repository_id: Some(9),
        language: Some("go".into()),
        file_path_pattern: Some("cmd/".into()),
    };
    for (field, value, check) in [
        ("language", "rust", "language"),
        ("lang", "python", "language"),
        ("repo", "2", "repo"),
        ("repo_id", "3", "repo"),
        ("repository", "4", "repo"),
        ("file", "src/", "path"),
        ("path", "lib/", "path"),
    ] {
        let merged = SearchCoordinator::merge_filters(Some(&api), &[inline(field, value)]).unwrap();
        match check {
            "language" => assert_eq!(merged.language.as_deref(), Some(value)),
            "repo" => assert_eq!(merged.repository_id, value.parse().ok()),
            _ => assert_eq!(merged.file_path_pattern.as_deref(), Some(value)),
        }
    }
    let only_inline = SearchCoordinator::merge_filters(None, &[inline("lang", "c")]).unwrap();
    assert_eq!(only_inline.language.as_deref(), Some("c"));
    assert!(only_inline.repository_id.is_none());
}

#[test]
fn language_names_map_to_kinds_case_insensitively() {
    for (name, kind) in [
        ("RUST", LanguageKind::Rust),
        ("python", LanguageKind::Python),
        ("JavaScript", LanguageKind::JavaScript),
        ("typescript", LanguageKind::TypeScript),
        ("tsx", LanguageKind::Tsx),
        ("java", LanguageKind::Java),
        ("go", LanguageKind::Go),
        ("c", LanguageKind::C),
        ("cpp", LanguageKind::Cpp),
        ("brainfuck", LanguageKind::PlainText),
    ] {
        assert_eq!(SearchCoordinator::language_from_name(name), kind, "{name}");
    }
    assert_eq!(
        SearchCoordinator::join_terms(&["a".into(), "b".into()]),
        "a b"
    );
    assert_eq!(SearchCoordinator::join_terms(&[]), "");
}

#[tokio::test]
async fn execute_returns_hits_ordered_by_score_with_metadata_from_the_store() {
    let backend = Arc::new(Recording {
        dimension: 4,
        hits: vec![
            hit(1, 0.9, "Rust", Some(1)),
            hit(2, 0.8, "Rust", Some(1)),
            hit(77, 0.7, "Python", None),
        ],
        seen: Mutex::default(),
    });
    let (coordinator, _file) = coordinator(backend.clone(), &[1, 2], 200, 10);

    let response = coordinator
        .execute(request("parse widgets quickly"))
        .await
        .unwrap();
    assert_eq!(response.total_found, 3);
    assert_eq!(response.results.len(), 3);
    assert!(!response.request_id.is_empty());
    assert!(response.query_time_ms >= 0.0);

    let scores: Vec<f32> = response.results.iter().map(|r| r.score).collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");

    let stored = response.results.iter().find(|r| r.chunk_id == 1).unwrap();
    assert_eq!(stored.metadata.file_path, PathBuf::from("stored_1.rs"));
    assert_eq!(
        (stored.metadata.start_line, stored.metadata.end_line),
        (3, 9)
    );
    assert!(
        !stored.metadata.checksum.is_empty(),
        "store supplies a checksum"
    );

    let unknown = response.results.iter().find(|r| r.chunk_id == 77).unwrap();
    assert_eq!(unknown.metadata.file_path, PathBuf::from("src/f77.rs"));
    assert_eq!(unknown.metadata.language, LanguageKind::Python);
    assert_eq!(unknown.metadata.start_line, 0);
    assert!(stored.highlights.len() <= 3);
    assert!(stored.highlights.iter().all(|h| !h.is_empty()));
    assert!(stored.content.is_empty());
}

#[tokio::test]
async fn execute_applies_request_and_default_limits() {
    let hits = (1..=8)
        .map(|i| hit(i, 1.0 / i as f32, "Rust", None))
        .collect();
    let backend = Arc::new(Recording {
        dimension: 4,
        hits,
        seen: Mutex::default(),
    });
    let (coordinator, _file) = coordinator(backend.clone(), &[], 200, 5);

    let defaulted = coordinator.execute(request("find parsers")).await.unwrap();
    assert_eq!(defaulted.results.len(), 5);

    let mut limited = request("find parsers");
    limited.limit = Some(2);
    assert_eq!(coordinator.execute(limited).await.unwrap().results.len(), 2);

    let limits: Vec<usize> = backend
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|(l, _)| *l)
        .collect();
    assert_eq!(limits, vec![5, 2]);
}

#[tokio::test]
async fn execute_passes_merged_filters_to_the_vector_backend() {
    let backend = Arc::new(Recording {
        dimension: 4,
        hits: vec![hit(1, 0.5, "Rust", Some(4))],
        seen: Mutex::default(),
    });
    let (coordinator, _file) = coordinator(backend.clone(), &[], 200, 10);

    let mut with_api = request("parsers");
    with_api.filters = Some(ApiFilters {
        repository_id: Some(4),
        language: Some("rust".into()),
        file_path_pattern: None,
    });
    coordinator.execute(with_api).await.unwrap();
    coordinator.execute(request("plain parsers")).await.unwrap();

    let seen = backend.seen.lock().unwrap();
    let first = seen[0].1.as_ref().expect("api filters forwarded");
    assert_eq!(first.repository_id, Some(4));
    assert_eq!(first.language.as_deref(), Some("rust"));
    assert!(seen[1].1.is_none(), "no filters means none sent");
}

#[tokio::test]
async fn execute_rejects_unparseable_queries() {
    let backend = Arc::new(Recording {
        dimension: 4,
        ..Default::default()
    });
    let (coordinator, _file) = coordinator(backend.clone(), &[], 16, 10);

    for query in ["", "   ", &"x".repeat(17)] {
        let err = coordinator.execute(request(query)).await.unwrap_err();
        assert!(matches!(err, SearchError::Parse(_)), "{query:?}: {err}");
    }
    let err = coordinator.execute(request("???")).await.unwrap_err();
    assert!(matches!(err, SearchError::Parse(_)), "{err}");
    assert!(err.to_string().starts_with("NLQ parsing failure"));
    assert!(backend.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn execute_surfaces_hybrid_engine_failures() {
    struct Failing;
    #[async_trait]
    impl VectorSearchBackend for Failing {
        fn dimension(&self) -> usize {
            4
        }
        async fn search_vectors(
            &self,
            _vector: Vec<f32>,
            _limit: usize,
            _filters: Option<VectorFilters>,
        ) -> Result<Vec<VectorHit>> {
            Err(anyhow::anyhow!("backend down"))
        }
    }
    let file = NamedTempFile::new().unwrap();
    MetadataWriter::new().finalize(file.path()).unwrap();
    let artifacts = Arc::new(FallbackArtifacts::new(Arc::new(PmiGraph::default())));
    let engine = Arc::new(HybridQueryEngine::new(
        Arc::new(Embedding(4)),
        Arc::new(Failing),
        Arc::new(FallbackEngine::new(
            artifacts.clone(),
            FallbackWeights::default(),
        )),
        artifacts,
    ));
    let coordinator = SearchCoordinator::new(
        QueryParser::new(100),
        IntentClassifier::with_defaults(),
        QueryEnricher::new(),
        engine,
        Arc::new(MetadataStore::load(file.path()).unwrap()),
        3,
    );
    let err = coordinator
        .execute(request("find parsers"))
        .await
        .unwrap_err();
    assert!(
        matches!(err, SearchError::Hybrid(ref m) if m.contains("backend down")),
        "{err}"
    );

    let mismatch = Arc::new(Recording {
        dimension: 8,
        ..Default::default()
    });
    let (coordinator, _file) = {
        let (c, f) = coordinator_with_embedding(mismatch);
        (c, f)
    };
    let err = coordinator
        .execute(request("find parsers"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("dimension mismatch"), "{err}");
}

fn coordinator_with_embedding(backend: Arc<Recording>) -> (SearchCoordinator, NamedTempFile) {
    let file = NamedTempFile::new().unwrap();
    MetadataWriter::new().finalize(file.path()).unwrap();
    let artifacts = Arc::new(FallbackArtifacts::new(Arc::new(PmiGraph::default())));
    let engine = Arc::new(HybridQueryEngine::new(
        Arc::new(Embedding(4)),
        Arc::new(backend),
        Arc::new(FallbackEngine::new(
            artifacts.clone(),
            FallbackWeights::default(),
        )),
        artifacts,
    ));
    let coordinator = SearchCoordinator::new(
        QueryParser::new(100),
        IntentClassifier::with_defaults(),
        QueryEnricher::new(),
        engine,
        Arc::new(MetadataStore::load(file.path()).unwrap()),
        3,
    );
    (coordinator, file)
}
