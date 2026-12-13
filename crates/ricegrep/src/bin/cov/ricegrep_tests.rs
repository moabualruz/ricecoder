use super::*;

#[test]
fn format_file_content_truncates_long_lines_on_a_char_boundary() {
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
