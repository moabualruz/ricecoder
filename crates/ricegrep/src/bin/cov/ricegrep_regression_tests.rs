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
