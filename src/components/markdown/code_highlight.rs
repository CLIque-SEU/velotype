//! Code-block syntax highlighting support.

use std::collections::HashMap;
use std::ops::Range;
#[cfg(feature = "code-highlight-core")]
use std::sync::LazyLock;

use gpui::Hsla;
#[cfg(feature = "code-highlight-core")]
use tree_sitter_highlight::{Highlight, HighlightConfiguration, HighlightEvent, Highlighter};

use crate::theme::ThemeColors;

/// Canonical language key used by the syntax-highlighting registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CodeLanguageKey {
    /// Rust source code.
    Rust,
    /// JavaScript without JSX.
    JavaScript,
    /// JavaScript with JSX syntax.
    JavaScriptJsx,
    /// TypeScript without TSX.
    TypeScript,
    /// TypeScript with TSX syntax.
    TypeScriptTsx,
    /// JSON data.
    Json,
    /// Markdown source.
    Markdown,
    /// POSIX-like shell scripts.
    Bash,
    /// C source code.
    C,
    /// C++ source code.
    Cpp,
    /// C# source code.
    CSharp,
    /// CSS stylesheets.
    Css,
    /// Go source code.
    Go,
    /// HTML markup.
    Html,
    /// Java source code.
    Java,
    /// PHP source code.
    Php,
    /// Python source code.
    Python,
    /// Ruby source code.
    Ruby,
    /// YAML configuration.
    Yaml,
    /// TOML configuration.
    Toml,
    /// Mermaid diagram source.
    Mermaid,
    /// Explicit plain-text alias; unknown language names do not resolve to this key.
    PlainText,
}

/// Semantic highlight classes mapped onto theme colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CodeHighlightClass {
    /// Comment text.
    Comment,
    /// Language keyword or reserved word.
    Keyword,
    /// String literal.
    String,
    /// Numeric literal.
    Number,
    /// Type name.
    Type,
    /// Level 1 heading content.
    Heading1,
    /// Level 2 heading content.
    Heading2,
    /// Level 3 and deeper heading content.
    Heading3,
    /// Bold emphasis content.
    StrongEmphasis,
    /// Italic emphasis content.
    Emphasis,
    /// Strikethrough content.
    Strikethrough,
    /// Function or callable identifier.
    Function,
    /// Constant identifier.
    Constant,
    /// Variable identifier.
    Variable,
    /// Object or record property.
    Property,
    /// Operator token.
    Operator,
    /// Punctuation token.
    Punctuation,
}

/// Highlighted byte range inside a code block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeHighlightSpan {
    /// Half-open UTF-8 byte range in the exact source passed to the highlighter.
    pub(crate) range: Range<usize>,
    /// Semantic class used to choose a theme color at render time.
    pub(crate) class: CodeHighlightClass,
}

/// Highlight result cached on a code block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CodeHighlightResult {
    /// Recognized language, even if its grammar is unavailable or highlighting failed.
    pub(crate) language: CodeLanguageKey,
    /// Ordered nonempty ranges; adjacent ranges with the same class are merged.
    pub(crate) spans: Vec<CodeHighlightSpan>,
    /// Sorted unique run boundaries (0, span edges, source length).
    pub(crate) boundaries: Vec<usize>,
}

impl CodeHighlightResult {
    /// Builds a result, precomputing the sorted boundaries used by text runs.
    fn new(language: CodeLanguageKey, spans: Vec<CodeHighlightSpan>, source_len: usize) -> Self {
        let mut boundaries = Vec::with_capacity(spans.len() * 2 + 2);
        boundaries.push(0);
        for span in &spans {
            boundaries.push(span.range.start);
            boundaries.push(span.range.end);
        }
        boundaries.push(source_len);
        boundaries.sort_unstable();
        boundaries.dedup();
        Self {
            language,
            spans,
            boundaries,
        }
    }
}

/// Language aliases accepted from fenced-code info strings.
#[derive(Clone, Copy)]
struct LanguageDescriptor {
    /// Stable key returned for any alias in this descriptor.
    key: CodeLanguageKey,
    /// Case-insensitive names accepted as the first fenced-code info token.
    aliases: &'static [&'static str],
}

/// Known language aliases, independent of which grammar features are enabled.
const LANGUAGE_DESCRIPTORS: &[LanguageDescriptor] = &[
    LanguageDescriptor {
        key: CodeLanguageKey::Rust,
        aliases: &["rust", "rs"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::JavaScript,
        aliases: &["javascript", "js"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::JavaScriptJsx,
        aliases: &["jsx"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::TypeScript,
        aliases: &["typescript", "ts"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::TypeScriptTsx,
        aliases: &["tsx"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Json,
        aliases: &["json"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Markdown,
        aliases: &["markdown", "md"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Bash,
        aliases: &["bash", "sh", "shell", "zsh"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::C,
        aliases: &["c", "h"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Cpp,
        aliases: &["cpp", "cxx", "cc", "hpp", "hxx"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::CSharp,
        aliases: &["csharp", "cs", "c#"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Css,
        aliases: &["css"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Go,
        aliases: &["go", "golang"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Html,
        aliases: &["html"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Java,
        aliases: &["java"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Php,
        aliases: &["php"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Python,
        aliases: &["python", "py"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Ruby,
        aliases: &["ruby", "rb"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Yaml,
        aliases: &["yaml", "yml"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Toml,
        aliases: &["toml"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::PlainText,
        aliases: &["text", "txt", "plain"],
    },
    LanguageDescriptor {
        key: CodeLanguageKey::Mermaid,
        aliases: &["mermaid"],
    },
];

/// Capture names configured in every grammar; tree-sitter highlight IDs index this slice.
const HIGHLIGHT_NAMES: &[&str] = &[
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
    "markdown.h1",
    "markdown.h2",
    "markdown.h3",
    "markdown.strikethrough",
];

/// Lazily built tree-sitter highlighter registry.
#[cfg(feature = "code-highlight-core")]
struct CodeHighlightRegistry {
    /// Successfully constructed configurations for enabled grammar bundles.
    configs: HashMap<CodeLanguageKey, HighlightConfiguration>,
}

/// Markdown block+inline configurations built once; `None` degrades to registry-only highlighting.
#[cfg(feature = "code-highlight-official")]
static MARKDOWN_CONFIGS: LazyLock<Option<(HighlightConfiguration, HighlightConfiguration)>> =
    LazyLock::new(|| Some((build_markdown_config()?, build_markdown_inline_config()?)));

/// Prebuilds highlight caches so the first source-mode keystroke never compiles queries.
pub(crate) fn warm_highlight_caches() {
    #[cfg(feature = "code-highlight-official")]
    LazyLock::force(&MARKDOWN_CONFIGS);
    #[cfg(feature = "code-highlight-core")]
    LazyLock::force(&CODE_HIGHLIGHT_REGISTRY);
}

/// Process-wide immutable configurations initialized on first highlighting request.
#[cfg(feature = "code-highlight-core")]
static CODE_HIGHLIGHT_REGISTRY: LazyLock<CodeHighlightRegistry> =
    LazyLock::new(CodeHighlightRegistry::new);

#[cfg(feature = "code-highlight-core")]
impl CodeHighlightRegistry {
    /// Builds enabled grammar configurations, silently omitting construction failures.
    fn new() -> Self {
        let mut configs = HashMap::new();
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Rust, build_rust_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(
            &mut configs,
            CodeLanguageKey::JavaScript,
            build_javascript_config(),
        );
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(
            &mut configs,
            CodeLanguageKey::JavaScriptJsx,
            build_jsx_config(),
        );
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(
            &mut configs,
            CodeLanguageKey::TypeScript,
            build_typescript_config(),
        );
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(
            &mut configs,
            CodeLanguageKey::TypeScriptTsx,
            build_tsx_config(),
        );
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Json, build_json_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(
            &mut configs,
            CodeLanguageKey::Markdown,
            build_markdown_config(),
        );
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Bash, build_bash_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::C, build_c_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Cpp, build_cpp_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::CSharp, build_csharp_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Css, build_css_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Go, build_go_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Html, build_html_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Java, build_java_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Php, build_php_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Python, build_python_config());
        #[cfg(feature = "code-highlight-official")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Ruby, build_ruby_config());
        #[cfg(feature = "code-highlight-config")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Yaml, build_yaml_config());
        #[cfg(feature = "code-highlight-config")]
        maybe_insert_config(&mut configs, CodeLanguageKey::Toml, build_toml_config());
        Self { configs }
    }

    /// Borrows the configured grammar, if the enabled bundle supplied one.
    fn config_for(&self, key: CodeLanguageKey) -> Option<&HighlightConfiguration> {
        self.configs.get(&key)
    }
}

/// Inserts a grammar only when configuration construction succeeded.
#[cfg(feature = "code-highlight-core")]
fn maybe_insert_config(
    configs: &mut HashMap<CodeLanguageKey, HighlightConfiguration>,
    key: CodeLanguageKey,
    config: Option<HighlightConfiguration>,
) {
    if let Some(config) = config {
        configs.insert(key, config);
    }
}

/// Compiles grammar queries and assigns the shared capture-name ordering.
/// Returns `None` when tree-sitter rejects the language or queries.
#[cfg(feature = "code-highlight-core")]
fn configure_highlights(
    language: tree_sitter::Language,
    name: &'static str,
    highlights_query: &str,
    injections_query: &str,
    locals_query: &str,
) -> Option<HighlightConfiguration> {
    let mut config = HighlightConfiguration::new(
        language,
        name,
        highlights_query,
        injections_query,
        locals_query,
    )
    .ok()?;
    config.configure(HIGHLIGHT_NAMES);
    Some(config)
}

/// Builds Rust highlighting with its bundled highlight and injection queries.
#[cfg(all(feature = "code-highlight-core", feature = "code-highlight-official"))]
fn build_rust_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_rust::LANGUAGE.into(),
        "rust",
        tree_sitter_rust::HIGHLIGHTS_QUERY,
        tree_sitter_rust::INJECTIONS_QUERY,
        "",
    )
}

/// Builds JavaScript highlighting with bundled injection and local-scope queries.
fn build_javascript_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_javascript::LANGUAGE.into(),
        "javascript",
        tree_sitter_javascript::HIGHLIGHT_QUERY,
        tree_sitter_javascript::INJECTIONS_QUERY,
        tree_sitter_javascript::LOCALS_QUERY,
    )
}

/// Adds JSX captures to the JavaScript grammar's base highlighting queries.
fn build_jsx_config() -> Option<HighlightConfiguration> {
    let query = format!(
        "{}\n{}",
        tree_sitter_javascript::HIGHLIGHT_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY
    );
    configure_highlights(
        tree_sitter_javascript::LANGUAGE.into(),
        "javascript",
        &query,
        tree_sitter_javascript::INJECTIONS_QUERY,
        tree_sitter_javascript::LOCALS_QUERY,
    )
}

/// Builds the TypeScript grammar with bundled captures and local-scope queries.
fn build_typescript_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "typescript",
        tree_sitter_typescript::HIGHLIGHTS_QUERY,
        "",
        tree_sitter_typescript::LOCALS_QUERY,
    )
}

/// Applies the TypeScript captures and local-scope queries to the TSX grammar.
fn build_tsx_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_typescript::LANGUAGE_TSX.into(),
        "tsx",
        tree_sitter_typescript::HIGHLIGHTS_QUERY,
        "",
        tree_sitter_typescript::LOCALS_QUERY,
    )
}

/// Builds JSON highlighting without injection or local-scope queries.
fn build_json_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_json::LANGUAGE.into(),
        "json",
        tree_sitter_json::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Builds Markdown block highlighting with bundled block injection queries.
fn build_markdown_config() -> Option<HighlightConfiguration> {
    // Per-level ATX captures let source-mode rendering theme H1/H2/H3 separately.
    const LEVEL_QUERY: &str = concat!(
        "(atx_heading (atx_h1_marker) heading_content: (inline) @markdown.h1)\n",
        "(atx_heading (atx_h2_marker) heading_content: (inline) @markdown.h2)\n",
        "(atx_heading (atx_h3_marker) heading_content: (inline) @markdown.h3)\n",
        "(atx_heading (atx_h4_marker) heading_content: (inline) @markdown.h3)\n",
        "(atx_heading (atx_h5_marker) heading_content: (inline) @markdown.h3)\n",
        "(atx_heading (atx_h6_marker) heading_content: (inline) @markdown.h3)\n",
    );
    configure_highlights(
        tree_sitter_md::LANGUAGE.into(),
        "markdown",
        &format!("{}\n{}", tree_sitter_md::HIGHLIGHT_QUERY_BLOCK, LEVEL_QUERY),
        tree_sitter_md::INJECTION_QUERY_BLOCK,
        "",
    )
}

/// Builds Markdown inline highlighting for block-injected content (emphasis, code spans, links).
fn build_markdown_inline_config() -> Option<HighlightConfiguration> {
    // The stock query does not capture GFM strikethrough; add it for source rendering.
    const STRIKETHROUGH_QUERY: &str = "(strikethrough) @markdown.strikethrough\n";
    configure_highlights(
        tree_sitter_md::INLINE_LANGUAGE.into(),
        "markdown-inline",
        &format!(
            "{}\n{}",
            tree_sitter_md::HIGHLIGHT_QUERY_INLINE,
            STRIKETHROUGH_QUERY
        ),
        "",
        "",
    )
}

/// Builds Bash highlighting from the grammar's bundled captures.
fn build_bash_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_bash::LANGUAGE.into(),
        "bash",
        tree_sitter_bash::HIGHLIGHT_QUERY,
        "",
        "",
    )
}

/// Builds C highlighting from the grammar's bundled captures.
fn build_c_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_c::LANGUAGE.into(),
        "c",
        tree_sitter_c::HIGHLIGHT_QUERY,
        "",
        "",
    )
}

/// Builds C++ highlighting from the grammar's bundled captures.
fn build_cpp_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_cpp::LANGUAGE.into(),
        "cpp",
        tree_sitter_cpp::HIGHLIGHT_QUERY,
        "",
        "",
    )
}

/// Builds C# highlighting from the grammar's bundled captures.
fn build_csharp_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_c_sharp::LANGUAGE.into(),
        "c_sharp",
        tree_sitter_c_sharp::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Builds CSS highlighting from the grammar's bundled captures.
fn build_css_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_css::LANGUAGE.into(),
        "css",
        tree_sitter_css::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Builds Go highlighting from the grammar's bundled captures.
fn build_go_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_go::LANGUAGE.into(),
        "go",
        tree_sitter_go::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Builds HTML highlighting with bundled capture and injection queries.
fn build_html_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_html::LANGUAGE.into(),
        "html",
        tree_sitter_html::HIGHLIGHTS_QUERY,
        tree_sitter_html::INJECTIONS_QUERY,
        "",
    )
}

/// Builds Java highlighting from the grammar's bundled captures.
fn build_java_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_java::LANGUAGE.into(),
        "java",
        tree_sitter_java::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Builds PHP highlighting with bundled capture and injection queries.
fn build_php_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_php::LANGUAGE_PHP.into(),
        "php",
        tree_sitter_php::HIGHLIGHTS_QUERY,
        tree_sitter_php::INJECTIONS_QUERY,
        "",
    )
}

/// Builds Python highlighting from the grammar's bundled captures.
fn build_python_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_python::LANGUAGE.into(),
        "python",
        tree_sitter_python::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Builds Ruby highlighting with bundled captures and local-scope queries.
fn build_ruby_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_ruby::LANGUAGE.into(),
        "ruby",
        tree_sitter_ruby::HIGHLIGHTS_QUERY,
        "",
        tree_sitter_ruby::LOCALS_QUERY,
    )
}

/// Builds YAML highlighting when the configuration-language bundle is enabled.
#[cfg(all(feature = "code-highlight-core", feature = "code-highlight-config"))]
fn build_yaml_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_yaml::LANGUAGE.into(),
        "yaml",
        tree_sitter_yaml::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Builds TOML highlighting when the configuration-language bundle is enabled.
#[cfg(all(feature = "code-highlight-core", feature = "code-highlight-config"))]
fn build_toml_config() -> Option<HighlightConfiguration> {
    configure_highlights(
        tree_sitter_toml::LANGUAGE.into(),
        "toml",
        tree_sitter_toml::HIGHLIGHTS_QUERY,
        "",
        "",
    )
}

/// Looks up an exact alias ignoring ASCII case, without trimming or tokenizing it.
fn descriptor_for_language(language: &str) -> Option<&'static LanguageDescriptor> {
    LANGUAGE_DESCRIPTORS.iter().find(|descriptor| {
        descriptor
            .aliases
            .iter()
            .any(|alias| alias.eq_ignore_ascii_case(language))
    })
}

/// Resolves the first whitespace-delimited info token; absent or unknown names return `None`.
pub(crate) fn resolve_code_language_key(language: Option<&str>) -> Option<CodeLanguageKey> {
    let normalized = language?
        .split_whitespace()
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())?;

    descriptor_for_language(normalized).map(|descriptor| descriptor.key)
}

/// Highlights source bytes for a recognized language; unknown names return `None`.
pub(crate) fn highlight_code_block(
    language: Option<&str>,
    source: &str,
) -> Option<CodeHighlightResult> {
    let key = resolve_code_language_key(language)?;

    // Markdown pairs block and inline grammar passes; block spans win on overlap.
    #[cfg(feature = "code-highlight-official")]
    if key == CodeLanguageKey::Markdown
        && let Some(result) = highlight_markdown_with_inline(source)
    {
        return Some(result);
    }

    #[cfg(feature = "code-highlight-core")]
    if let Some(config) = CODE_HIGHLIGHT_REGISTRY.config_for(key) {
        let mut highlighter = Highlighter::new();
        let spans = spans_from_highlight_events(
            highlighter
                .highlight(config, source.as_bytes(), None, None, |_| None)
                .ok()?,
        );
        return Some(CodeHighlightResult::new(key, spans, source.len()));
    }

    Some(CodeHighlightResult::new(key, Vec::new(), source.len()))
}

/// Collects highlight spans from a tree-sitter highlight event stream.
fn spans_from_highlight_events(
    events: impl Iterator<Item = Result<HighlightEvent, tree_sitter_highlight::Error>>,
) -> Vec<CodeHighlightSpan> {
    let mut spans = Vec::new();
    let mut active = Vec::new();
    for event in events {
        let Ok(event) = event else { continue };
        match event {
            HighlightEvent::Source { start, end } => {
                if let Some(class) = active.last().copied() {
                    push_highlight_span(&mut spans, start..end, class);
                }
            }
            HighlightEvent::HighlightStart(highlight) => {
                if let Some(class) = class_for_highlight(highlight) {
                    active.push(class);
                }
            }
            HighlightEvent::HighlightEnd => {
                active.pop();
            }
        }
    }
    spans
}

/// Highlights raw Markdown source (block + inline grammar passes) onto theme colors.
pub(crate) fn highlight_markdown_source(source: &str) -> CodeHighlightResult {
    highlight_code_block(Some("markdown"), source)
        .expect("the markdown language key resolves to a registered grammar")
}

/// Runs Markdown block and inline grammar passes, merging with block precedence.
#[cfg(feature = "code-highlight-official")]
fn highlight_markdown_with_inline(source: &str) -> Option<CodeHighlightResult> {
    let Some((markdown_config, inline_config)) = MARKDOWN_CONFIGS.as_ref() else {
        return None;
    };
    let mut highlighter = Highlighter::new();

    let block_spans = spans_from_highlight_events(
        highlighter
            .highlight(
                markdown_config,
                source.as_bytes(),
                None,
                None,
                |injection_name| {
                    resolve_code_language_key(Some(injection_name))
                        .and_then(|key| CODE_HIGHLIGHT_REGISTRY.config_for(key))
                },
            )
            .ok()?,
    );
    let inline_spans = spans_from_highlight_events(
        highlighter
            .highlight(inline_config, source.as_bytes(), None, None, |_| None)
            .ok()?,
    );

    // Linear merge over sorted spans: the first block past the advance point decides overlap.
    let mut spans = Vec::with_capacity(block_spans.len() + inline_spans.len());
    let mut block_index = 0usize;
    for span in inline_spans {
        while block_index < block_spans.len()
            && block_spans[block_index].range.end <= span.range.start
        {
            block_index += 1;
        }
        let overlaps_block = block_spans
            .get(block_index)
            .is_some_and(|block| block.range.start < span.range.end);
        if !overlaps_block {
            spans.push(span);
        }
    }
    spans.extend(block_spans);
    spans.sort_by_key(|span| span.range.start);

    Some(CodeHighlightResult::new(
        CodeLanguageKey::Markdown,
        spans,
        source.len(),
    ))
}

/// Appends a nonempty source range, merging it with an adjacent span of the same class.
fn push_highlight_span(
    spans: &mut Vec<CodeHighlightSpan>,
    range: Range<usize>,
    class: CodeHighlightClass,
) {
    if range.start >= range.end {
        return;
    }

    if let Some(last) = spans.last_mut()
        && last.class == class
        && last.range.end == range.start
    {
        last.range.end = range.end;
        return;
    }

    spans.push(CodeHighlightSpan { range, class });
}

/// Maps a configured capture ID to its theme class, rejecting unmapped IDs or names.
#[cfg(feature = "code-highlight-core")]
fn class_for_highlight(highlight: Highlight) -> Option<CodeHighlightClass> {
    let name = HIGHLIGHT_NAMES.get(highlight.0)?;
    Some(match *name {
        "comment" => CodeHighlightClass::Comment,
        "keyword" | "tag" => CodeHighlightClass::Keyword,
        "string" | "string.special" | "string.escape" | "embedded" | "text.literal"
        | "text.uri" | "text.reference" => CodeHighlightClass::String,
        "number" => CodeHighlightClass::Number,
        "type" | "type.builtin" | "module" | "text.title" => CodeHighlightClass::Type,
        "markdown.h1" => CodeHighlightClass::Heading1,
        "markdown.h2" => CodeHighlightClass::Heading2,
        "markdown.h3" => CodeHighlightClass::Heading3,
        "text.strong" => CodeHighlightClass::StrongEmphasis,
        "text.emphasis" => CodeHighlightClass::Emphasis,
        "markdown.strikethrough" => CodeHighlightClass::Strikethrough,
        "function" | "function.builtin" | "constructor" => CodeHighlightClass::Function,
        "constant" | "constant.builtin" => CodeHighlightClass::Constant,
        "variable" | "variable.builtin" | "variable.parameter" => CodeHighlightClass::Variable,
        "property" | "property.builtin" | "attribute" => CodeHighlightClass::Property,
        "operator" => CodeHighlightClass::Operator,
        "punctuation" | "punctuation.bracket" | "punctuation.delimiter" | "punctuation.special" => {
            CodeHighlightClass::Punctuation
        }
        _ => return None,
    })
}

/// Selects the current theme color without storing colors in the highlight cache.
pub(crate) fn code_highlight_color(colors: &ThemeColors, class: CodeHighlightClass) -> Hsla {
    match class {
        CodeHighlightClass::Comment => colors.code_syntax_comment,
        CodeHighlightClass::Keyword => colors.code_syntax_keyword,
        CodeHighlightClass::String => colors.code_syntax_string,
        CodeHighlightClass::Number => colors.code_syntax_number,
        CodeHighlightClass::Type => colors.code_syntax_type,
        CodeHighlightClass::Heading1 => colors.text_h1,
        CodeHighlightClass::Heading2 => colors.text_h2,
        CodeHighlightClass::Heading3 => colors.text_h3,
        CodeHighlightClass::StrongEmphasis => colors.text_default,
        CodeHighlightClass::Emphasis => colors.text_default,
        CodeHighlightClass::Strikethrough => colors.text_default,
        CodeHighlightClass::Function => colors.code_syntax_function,
        CodeHighlightClass::Constant => colors.code_syntax_constant,
        CodeHighlightClass::Variable => colors.code_syntax_variable,
        CodeHighlightClass::Property => colors.code_syntax_property,
        CodeHighlightClass::Operator => colors.code_syntax_operator,
        CodeHighlightClass::Punctuation => colors.code_syntax_punctuation,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CodeHighlightClass, CodeLanguageKey, highlight_code_block, highlight_markdown_source,
        resolve_code_language_key,
    };

    #[test]
    fn markdown_source_highlights_headings_fences_and_code_spans() {
        let source = "# Title\n\n```rust\nfn x() {}\n```\n\nSome `code` span.";
        let result = highlight_markdown_source(source);

        // ATX heading text maps per level (Heading1/2/3); setext and other
        // title-shaped text still falls back to the uniform Type span.
        let has_h1_span = result.spans.iter().any(|span| {
            span.class == CodeHighlightClass::Heading1
                && source[span.range.clone()].contains("Title")
        });
        let has_h3_span = result.spans.iter().any(|span| {
            span.class == CodeHighlightClass::Heading3 && source[span.range.clone()].contains("x")
        });
        assert!(has_h1_span, "H1 content should map to a Heading1 span");
        assert!(
            !has_h3_span,
            "a document without H3 content must not produce Heading3 spans"
        );

        let source_with_marks = "*em* **strong** ~~struck~~";
        let marked = highlight_markdown_source(source_with_marks);
        let spans_over = |needle: &str, class: CodeHighlightClass| {
            marked.spans.iter().any(|span| {
                span.class == class && source_with_marks[span.range.clone()].contains(needle)
            })
        };
        assert!(spans_over("em", CodeHighlightClass::Emphasis));
        assert!(spans_over("strong", CodeHighlightClass::StrongEmphasis));
        assert!(spans_over("struck", CodeHighlightClass::Strikethrough));

        let fence_start = source.find("```rust").expect("fence present");
        let has_punctuation_on_fence_marker = result.spans.iter().any(|span| {
            span.class == CodeHighlightClass::Punctuation
                && span.range.start >= fence_start
                && span.range.start < fence_start + 3
        });
        assert!(
            has_punctuation_on_fence_marker,
            "fence markers should map to Punctuation spans"
        );

        // The rust injection resolves through the registry, so fence content gets language spans.
        let fence_body = fence_start..source.len();
        let has_keyword_or_function_in_fence = result.spans.iter().any(|span| {
            fence_body.contains(&span.range.start)
                && matches!(
                    span.class,
                    CodeHighlightClass::Keyword | CodeHighlightClass::Function
                )
        });
        assert!(
            has_keyword_or_function_in_fence,
            "fence content should be highlighted with the injected language"
        );

        let code_span_start = source.find("`code`").expect("code span present");
        let has_string_span_over_code = result.spans.iter().any(|span| {
            span.class == CodeHighlightClass::String
                && span.range.start >= code_span_start
                && span.range.end <= code_span_start + "`code`".len()
        });
        assert!(
            has_string_span_over_code,
            "unexpected spans: {:?}",
            result.spans
        );
    }

    #[test]
    fn markdown_source_with_only_plain_text_yields_spans_without_panics() {
        let result = highlight_markdown_source("plain paragraph text");
        assert!(
            result.spans.len() <= 1,
            "unexpected spans: {:?}",
            result.spans
        );
    }

    #[test]
    fn balanced_bundle_aliases_resolve_to_expected_keys() {
        assert_eq!(
            resolve_code_language_key(Some("rust")),
            Some(CodeLanguageKey::Rust)
        );
        assert_eq!(
            resolve_code_language_key(Some("js")),
            Some(CodeLanguageKey::JavaScript)
        );
        assert_eq!(
            resolve_code_language_key(Some("jsx")),
            Some(CodeLanguageKey::JavaScriptJsx)
        );
        assert_eq!(
            resolve_code_language_key(Some("ts")),
            Some(CodeLanguageKey::TypeScript)
        );
        assert_eq!(
            resolve_code_language_key(Some("tsx")),
            Some(CodeLanguageKey::TypeScriptTsx)
        );
        assert_eq!(
            resolve_code_language_key(Some("sh")),
            Some(CodeLanguageKey::Bash)
        );
        assert_eq!(
            resolve_code_language_key(Some("hpp")),
            Some(CodeLanguageKey::Cpp)
        );
        assert_eq!(
            resolve_code_language_key(Some("c#")),
            Some(CodeLanguageKey::CSharp)
        );
        assert_eq!(
            resolve_code_language_key(Some("golang")),
            Some(CodeLanguageKey::Go)
        );
        assert_eq!(
            resolve_code_language_key(Some("py")),
            Some(CodeLanguageKey::Python)
        );
        assert_eq!(
            resolve_code_language_key(Some("rb")),
            Some(CodeLanguageKey::Ruby)
        );
        assert_eq!(
            resolve_code_language_key(Some("yml")),
            Some(CodeLanguageKey::Yaml)
        );
        assert_eq!(
            resolve_code_language_key(Some("plain")),
            Some(CodeLanguageKey::PlainText)
        );
        assert_eq!(
            resolve_code_language_key(Some("mermaid")),
            Some(CodeLanguageKey::Mermaid)
        );
        assert_eq!(resolve_code_language_key(Some("unknown")), None);
    }

    #[test]
    fn plain_fallback_languages_produce_empty_spans() {
        let mermaid = highlight_code_block(Some("mermaid"), "graph TD;\nA-->B")
            .expect("known plain fallback should still produce a result");
        assert_eq!(mermaid.language, CodeLanguageKey::Mermaid);
        assert!(mermaid.spans.is_empty());

        let text = highlight_code_block(Some("text"), "just text")
            .expect("plain text should still produce a result");
        assert_eq!(text.language, CodeLanguageKey::PlainText);
        assert!(text.spans.is_empty());
    }

    #[cfg(all(feature = "code-highlight-core", feature = "code-highlight-official"))]
    #[test]
    fn default_official_highlight_bundle_produces_spans() {
        let samples = [
            ("rust", "fn main() {\n    let value: i32 = 42;\n}\n"),
            ("js", "function greet(name) { return `hi ${name}`; }\n"),
            ("jsx", "const App = () => <div className=\"x\">Hi</div>;\n"),
            (
                "ts",
                "type User = { id: number };\nconst user: User = { id: 1 };\n",
            ),
            (
                "tsx",
                "const App = (): JSX.Element => <button>OK</button>;\n",
            ),
            ("json", "{\n  \"answer\": 42\n}\n"),
            ("md", "# Heading\n\n`code`\n"),
            ("bash", "echo \"hello\"\nif [ -f file ]; then echo ok; fi\n"),
            ("c", "int main(void) { return 0; }\n"),
            ("cpp", "class Box { public: int value = 1; };\n"),
            (
                "csharp",
                "class App { static void Main() { var x = 1; } }\n",
            ),
            ("css", "body { color: #fff; display: grid; }\n"),
            ("go", "package main\nfunc main() { println(\"hi\") }\n"),
            ("html", "<div class=\"card\"><span>Hi</span></div>\n"),
            (
                "java",
                "class App { int add(int a, int b) { return a + b; } }\n",
            ),
            ("php", "<?php echo \"hi\"; $x = 1; ?>\n"),
            ("python", "def double(x):\n    return x * 2\n"),
            ("ruby", "def hello(name)\n  puts \"Hi #{name}\"\nend\n"),
        ];

        for (language, sample) in samples {
            let result = highlight_code_block(Some(language), sample)
                .expect("known language should produce a result");
            assert!(
                !result.spans.is_empty(),
                "expected non-empty spans for {language}"
            );
        }
    }

    #[cfg(all(feature = "code-highlight-core", feature = "code-highlight-config"))]
    #[test]
    fn config_language_bundle_produces_spans() {
        let yaml = highlight_code_block(Some("yaml"), "key:\n  - value\n")
            .expect("yaml should produce a result");
        assert!(!yaml.spans.is_empty());

        let toml = highlight_code_block(
            Some("toml"),
            "[package]\nname = \"velotype\"\nversion = \"0.1.0\"\n",
        )
        .expect("toml should produce a result");
        assert!(!toml.spans.is_empty());
    }
}
