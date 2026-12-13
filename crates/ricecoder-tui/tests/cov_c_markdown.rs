use ratatui::style::Color;
use ricecoder_tui::markdown::{MarkdownElement as E, MarkdownParser};

fn s(x: &str) -> String {
    x.to_string()
}

#[test]
fn block_classification() {
    assert!(E::Header(1, s("h")).is_block());
    assert!(E::CodeBlock(None, s("c")).is_block());
    assert!(E::ListItem(s("i")).is_block());
    for e in [
        E::Text(s("t")),
        E::Bold(s("b")),
        E::Italic(s("i")),
        E::Code(s("c")),
        E::Link(s("a"), s("b")),
        E::Newline,
    ] {
        assert!(!e.is_block(), "{e:?}");
    }
}

#[test]
fn empty_input_yields_nothing() {
    assert!(MarkdownParser::parse("").is_empty());
}

#[test]
fn plain_line_gets_newline() {
    assert_eq!(
        MarkdownParser::parse("hello world"),
        vec![E::Text(s("hello world")), E::Newline]
    );
}

#[test]
fn headers_levels_and_trim() {
    assert_eq!(
        MarkdownParser::parse("# One\n###   Three  "),
        vec![E::Header(1, s("One")), E::Header(3, s("Three"))]
    );
}

#[test]
fn list_items_with_dash_and_star() {
    assert_eq!(
        MarkdownParser::parse("- a\n* b  "),
        vec![E::ListItem(s("a")), E::ListItem(s("b"))]
    );
}

#[test]
fn code_block_with_language() {
    let got = MarkdownParser::parse("```rust\nfn main() {}\nlet x = 1;\n```\nafter");
    assert_eq!(
        got,
        vec![
            E::CodeBlock(Some(s("rust")), s("fn main() {}\nlet x = 1;")),
            E::Text(s("after")),
            E::Newline
        ]
    );
}

#[test]
fn code_block_without_language_and_unterminated() {
    assert_eq!(
        MarkdownParser::parse("```\nabc"),
        vec![E::CodeBlock(None, s("abc"))]
    );
}

#[test]
fn inline_bold_italic_code_link() {
    assert_eq!(
        MarkdownParser::parse("a **b** *c* `d` [e](http://x) f"),
        vec![
            E::Text(s("a ")),
            E::Bold(s("b")),
            E::Text(s(" ")),
            E::Italic(s("c")),
            E::Text(s(" ")),
            E::Code(s("d")),
            E::Text(s(" ")),
            E::Link(s("e"), s("http://x")),
            E::Text(s(" f")),
            E::Newline
        ]
    );
}

#[test]
fn underscore_markers_work_like_stars() {
    assert_eq!(
        MarkdownParser::parse("__bold__ _it_"),
        vec![
            E::Bold(s("bold")),
            E::Text(s(" ")),
            E::Italic(s("it")),
            E::Newline
        ]
    );
}

#[test]
fn bracket_without_url_emits_no_link() {
    let got = MarkdownParser::parse("see [only text] now");
    assert!(!got.iter().any(|e| matches!(e, E::Link(..))));
    assert_eq!(got.last(), Some(&E::Newline));
}

#[test]
fn render_plain_each_element() {
    let out = MarkdownParser::render_plain(&[
        E::Header(2, s("T")),
        E::Text(s("x ")),
        E::Bold(s("b")),
        E::Italic(s("i")),
        E::Code(s("c")),
        E::Link(s("l"), s("u")),
        E::Newline,
        E::ListItem(s("li")),
        E::CodeBlock(Some(s("sh")), s("ls")),
        E::CodeBlock(None, s("pwd")),
    ]);
    assert_eq!(
        out,
        "## T\nx **b***i*`c`[l](u)\n- li\n```sh\nls\n```\n```\npwd\n```\n"
    );
}

#[test]
fn parse_then_render_roundtrips_supported_syntax() {
    let src = "# Title\n- item\nplain **bold** and `code`\n";
    let out = MarkdownParser::render_plain(&MarkdownParser::parse(src));
    assert_eq!(out, src);
}

fn text_of(line: &ratatui::text::Line<'_>) -> String {
    line.spans.iter().map(|s| s.content.as_ref()).collect()
}

#[test]
fn highlight_plain_text_without_language() {
    let lines = MarkdownParser::highlight("one\ntwo\n", None);
    assert_eq!(lines.len(), 2);
    assert_eq!(text_of(&lines[0]), "one\n");
    assert_eq!(text_of(&lines[1]), "two\n");
}

#[test]
fn highlight_rust_produces_multiple_colored_spans() {
    let lines = MarkdownParser::highlight("fn main() {}\n", Some("rust"));
    assert_eq!(lines.len(), 1);
    assert_eq!(text_of(&lines[0]), "fn main() {}\n");
    assert!(lines[0].spans.len() > 1);
    let colors: std::collections::HashSet<_> = lines[0].spans.iter().map(|s| s.style.fg).collect();
    assert!(colors.len() > 1);
    assert!(colors.iter().all(|c| matches!(c, Some(Color::Rgb(..)))));
}

#[test]
fn highlight_unknown_language_falls_back_to_plain() {
    let lines = MarkdownParser::highlight("x = 1", Some("definitely-not-a-lang"));
    assert_eq!(lines.len(), 1);
    assert_eq!(text_of(&lines[0]), "x = 1");
}

#[test]
fn highlight_empty_code_has_no_lines() {
    assert!(MarkdownParser::highlight("", Some("rust")).is_empty());
}
