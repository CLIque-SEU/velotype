//! Bench: per-keystroke cost of the two-pass raw Markdown source highlight.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use tree_sitter_highlight::{Error, HighlightConfiguration, HighlightEvent, Highlighter};
use tree_sitter_md as tree_sitter_md_crate;

const FIXTURE_SMALL: &str = "\
# Notes

Some intro paragraph with `code` and a [link](https://example.com).

## Work

- task one
- task two with **bold** and *italic*

```rust
fn main() {
    println!(\"hello\");
}
```

> a quote line

## Ideas

- another list with `more code`
";

fn build_markdown_block_config() -> Option<HighlightConfiguration> {
    let mut config = HighlightConfiguration::new(
        tree_sitter_md_crate::LANGUAGE.into(),
        "markdown",
        tree_sitter_md_crate::HIGHLIGHT_QUERY_BLOCK,
        tree_sitter_md_crate::INJECTION_QUERY_BLOCK,
        "",
    )
    .ok()?;
    config.configure(&[
        "attribute",
        "comment",
        "constant",
        "constant.builtin",
        "constructor",
        "embedded",
        "function",
        "function.builtin",
        "keyword",
        "module",
        "none",
        "number",
        "operator",
        "property",
        "property.builtin",
        "punctuation",
        "punctuation.bracket",
        "punctuation.delimiter",
        "punctuation.special",
        "string",
        "string.escape",
        "string.special",
        "tag",
        "text.emphasis",
        "text.literal",
        "text.reference",
        "text.strong",
        "text.title",
        "text.uri",
        "type",
        "type.builtin",
        "variable",
        "variable.builtin",
        "variable.parameter",
    ]);
    Some(config)
}

fn build_markdown_inline_config() -> Option<HighlightConfiguration> {
    let mut config = HighlightConfiguration::new(
        tree_sitter_md_crate::INLINE_LANGUAGE.into(),
        "markdown-inline",
        tree_sitter_md_crate::HIGHLIGHT_QUERY_INLINE,
        "",
        "",
    )
    .ok()?;
    config.configure(&[
        "attribute",
        "comment",
        "constant",
        "constant.builtin",
        "constructor",
        "embedded",
        "function",
        "function.builtin",
        "keyword",
        "module",
        "none",
        "number",
        "operator",
        "property",
        "property.builtin",
        "punctuation",
        "punctuation.bracket",
        "punctuation.delimiter",
        "punctuation.special",
        "string",
        "string.escape",
        "string.special",
        "tag",
        "text.emphasis",
        "text.literal",
        "text.reference",
        "text.strong",
        "text.title",
        "text.uri",
        "type",
        "type.builtin",
        "variable",
        "variable.builtin",
        "variable.parameter",
    ]);
    Some(config)
}

fn collect_spans(
    events: impl Iterator<Item = Result<HighlightEvent, Error>>,
) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut active = Vec::new();
    for event in events {
        let Ok(event) = event else { continue };
        match event {
            HighlightEvent::Source { start, end } => {
                if active.last().is_some() {
                    spans.push((start, end));
                }
            }
            HighlightEvent::HighlightStart(class) => active.push(class),
            HighlightEvent::HighlightEnd => {
                active.pop();
            }
        }
    }
    spans
}

/// Mirrors the production two-pass highlight flow: block pass, inline pass, merge.
fn highlight_two_pass(
    markdown_config: &HighlightConfiguration,
    inline_config: &HighlightConfiguration,
    source: &str,
) -> Vec<(usize, usize)> {
    let mut highlighter = Highlighter::new();

    let block_spans = highlighter
        .highlight(markdown_config, source.as_bytes(), None, None, |_| None)
        .map(collect_spans)
        .unwrap_or_default();
    let mut inline_spans = highlighter
        .highlight(inline_config, source.as_bytes(), None, None, |_| None)
        .map(collect_spans)
        .unwrap_or_default();

    inline_spans.retain(|span| {
        !block_spans
            .iter()
            .any(|block| span.0 < block.1 && block.0 < span.1)
    });

    let mut spans = block_spans;
    spans.extend(inline_spans);
    spans.sort();
    spans
}

fn bench_highlight(c: &mut Criterion) {
    let markdown_config = build_markdown_block_config().expect("block config");
    let inline_config = build_markdown_inline_config().expect("inline config");
    let large: String = FIXTURE_SMALL.repeat(10);

    // Steady-state cost: configs are built once; each keystroke only walks events.
    c.bench_function("highlight_markdown_source/small (~40 lines)", |b| {
        b.iter(|| highlight_two_pass(&markdown_config, &inline_config, black_box(FIXTURE_SMALL)))
    });
    c.bench_function("highlight_markdown_source/large (~400 lines)", |b| {
        b.iter(|| highlight_two_pass(&markdown_config, &inline_config, black_box(large.as_str())))
    });
}

criterion_group!(benches, bench_highlight);
criterion_main!(benches);
