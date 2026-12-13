use futures::StreamExt;
use ricegrep::chunking::{
    Chunk, ChunkProducer, ChunkingConfig, ChunkingError, LanguageKind, RepositorySource,
};
use tempfile::TempDir;

fn repo(files: &[(&str, &[u8])]) -> TempDir {
    let dir = tempfile::Builder::new()
        .prefix("rgchunk")
        .tempdir()
        .unwrap();
    for (name, bytes) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    dir
}

async fn chunks_with(config: ChunkingConfig, dir: &TempDir) -> Vec<Chunk> {
    let producer = ChunkProducer::builder().config(config).build();
    let stream = producer
        .chunk_stream(RepositorySource::new(dir.path()))
        .unwrap();
    futures::pin_mut!(stream);
    let mut chunks = Vec::new();
    while let Some(item) = stream.next().await {
        chunks.push(item.unwrap());
    }
    chunks
}

fn config(max_tokens: usize, overlap: usize) -> ChunkingConfig {
    ChunkingConfig {
        max_chunk_tokens: max_tokens,
        chunk_overlap_tokens: overlap,
        ..ChunkingConfig::default()
    }
}

fn numbered_lines(count: usize) -> String {
    (1..=count)
        .map(|n| format!("entry{n} alpha beta gamma"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn unknown_file_types_are_split_into_contiguous_line_chunks() {
    let body = numbered_lines(30);
    let dir = repo(&[("notes.zzz", body.as_bytes())]);
    let chunks = chunks_with(config(24, 0), &dir).await;

    assert!(chunks.len() > 1, "long file should split: {}", chunks.len());
    assert!(chunks.iter().all(|c| c.language == LanguageKind::PlainText));
    assert_eq!(chunks[0].start_line, 1);
    for pair in chunks.windows(2) {
        assert_eq!(
            pair[1].start_line,
            pair[0].end_line + 1,
            "no gaps or overlap"
        );
        assert_eq!(pair[1].id, pair[0].id + 1);
    }
    assert_eq!(chunks.last().unwrap().end_line, 30);
    let rejoined = chunks
        .iter()
        .map(|c| c.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(rejoined, body);
    assert!(chunks.iter().all(|c| c.metadata.chunk_id == c.id));
    assert!(chunks.iter().all(|c| c.metadata.token_count > 0));
    assert!(chunks.iter().all(|c| !c.metadata.checksum.is_empty()));
    assert!(chunks
        .iter()
        .all(|c| c.identifier_tokens.contains(&"alpha".to_string())));
}

#[tokio::test]
async fn overlap_repeats_trailing_lines_at_the_start_of_the_next_chunk() {
    let body = numbered_lines(30);
    let dir = repo(&[("notes.zzz", body.as_bytes())]);
    let chunks = chunks_with(config(24, 2), &dir).await;
    assert!(chunks.len() > 1);
    for pair in chunks.windows(2) {
        assert!(
            pair[1].start_line == pair[0].end_line - 1,
            "chunk {} should repeat the last two lines of chunk {}",
            pair[1].id,
            pair[0].id
        );
    }
    assert_eq!(chunks.last().unwrap().end_line, 30);
}

#[tokio::test]
async fn short_files_become_a_single_chunk_with_exact_line_span() {
    let dir = repo(&[("small.zzz", b"one\ntwo\nthree")]);
    let chunks = chunks_with(ChunkingConfig::default(), &dir).await;
    assert_eq!(chunks.len(), 1);
    assert_eq!((chunks[0].start_line, chunks[0].end_line), (1, 3));
    assert_eq!(chunks[0].text, "one\ntwo\nthree");
}

#[tokio::test]
async fn source_files_are_chunked_by_semantic_unit() {
    let source = "pub fn first() -> u32 {\n    1\n}\n\npub fn second() -> u32 {\n    2\n}\n";
    let dir = repo(&[("lib.rs", source.as_bytes())]);
    let chunks = chunks_with(ChunkingConfig::default(), &dir).await;
    assert!(chunks.iter().all(|c| c.language == LanguageKind::Rust));
    let texts: Vec<&str> = chunks.iter().map(|c| c.text.as_str()).collect();
    assert!(texts.iter().any(|t| t.contains("fn first")), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("fn second")), "{texts:?}");
    let first = chunks.iter().find(|c| c.text.contains("fn first")).unwrap();
    assert_eq!(first.start_line, 1);
    assert!(first.identifiers.contains(&"first".to_string()));
}

#[tokio::test]
async fn oversized_and_unreadable_files_are_skipped_without_failing_the_stream() {
    let big = "x".repeat(200);
    let dir = repo(&[
        ("big.zzz", big.as_bytes()),
        ("binary.zzz", &[0xff, 0xfe, 0xfd, 0x00]),
        ("ok.zzz", b"fine"),
    ]);
    let chunks = chunks_with(
        ChunkingConfig {
            max_file_size_bytes: 100,
            ..ChunkingConfig::default()
        },
        &dir,
    )
    .await;
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].file_path.ends_with("ok.zzz"));
}

#[tokio::test]
async fn ids_continue_across_files() {
    let dir = repo(&[("a.zzz", b"alpha"), ("b.zzz", b"beta")]);
    let chunks = chunks_with(ChunkingConfig::default(), &dir).await;
    let mut ids: Vec<u64> = chunks.iter().map(|c| c.id).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec![0, 1]);
}

#[tokio::test]
async fn missing_repository_root_is_reported_as_an_error() {
    let producer = ChunkProducer::builder().build();
    let result = producer.chunk_stream(RepositorySource::new("/definitely/not/here"));
    assert!(result.is_err());
    let _: Option<ChunkingError> = result.err();
}
