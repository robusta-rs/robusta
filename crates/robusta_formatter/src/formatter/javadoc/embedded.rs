use std::borrow::Cow;
use std::ops::Range;

use robusta_allocator::Allocator;
use robusta_ast::{ClassMember, CompilationUnit, CompilationUnitContent, TypeDeclaration};
use robusta_commonmark_java::{Arena, node::Node};
use robusta_formatter_core::{Format, SourceText, text_width};
use robusta_javadoc::{Javadoc, JavadocKind, Javadocs, Structure, balanced_inline_end};
use robusta_span::GetSpan;

use crate::ast_nodes::{AstNode, AstNodes};
use crate::formatter::trivia::FormatTrailingComments;
use crate::formatter::{
    Comments, JavaFormatContext, JavaFormatterExt as _, javadoc::JavadocDeclarations,
};
use crate::print::class::body::join_type_members;
use crate::{LineEnding, LineWidth, Options};

use super::blocks::Block;
use super::html::{Break, Unit, UnitContent};
use super::markdown::{
    MarkdownParse, Replaced, Tree, children, continuation_prefix, remove_margin, replace_tags,
    sections,
};
use super::{write_markdown, write_units};

/// What formatting the snippets of one comment shares.
#[derive(Clone, Copy)]
struct SnippetContext<'a> {
    allocator: &'a Allocator,
    options: &'a Options,
}

/// Rewrite snippets after host layout fixes the comment's indentation.
pub fn format_embedded(allocator: &Allocator, code: String, options: &Options) -> String {
    if options.javadoc.is_none()
        || !(may_contain_tagged_code(&code) || code.contains("///") && code.contains("```"))
    {
        return code;
    }
    let parsed = robusta_parser::Source::from_str(&code, allocator).parse();
    if !parsed.diagnostics.is_empty() {
        return code;
    }
    let comments = Comments::new(SourceText::new(parsed.unit.source_text), &parsed.unit.comments)
        .with_declarations(JavadocDeclarations::collect(&parsed.unit));
    let mut edits = Vec::new();
    for document in Javadocs::new(&code, &parsed.unit.comments) {
        if !comments.is_rewritable(document) {
            continue;
        }
        let kind = document.kind();
        if kind == JavadocKind::Traditional && !may_contain_tagged_code(document.text()) {
            continue;
        }
        let indent = comment_indent(document, &code, options);
        let columns = text_width(&indent, options.indent_width) as usize;
        let snippet_options = snippet_options(options, columns);
        if let Some(content) = format_content(
            SnippetContext { allocator, options: &snippet_options },
            &document.literal_lines().expect("literal Javadoc delimiters").join("\n"),
            kind,
        ) {
            let comment = with_margins(allocator, &parsed.unit, &content, kind, options);
            edits.push((document.span(), indented(&comment, &indent, options)));
        }
    }
    if edits.is_empty() {
        return code;
    }
    let mut output = String::with_capacity(code.len());
    let mut cursor = 0;
    for (span, replacement) in edits {
        output.push_str(&code[cursor..span.start as usize]);
        output.push_str(&replacement);
        cursor = span.end as usize;
    }
    output.push_str(&code[cursor..]);
    output
}

fn may_contain_tagged_code(text: &str) -> bool {
    text.contains("{@snippet")
        || text.contains("{@code")
            && text.as_bytes().windows(4).any(|tag| tag.eq_ignore_ascii_case(b"<pre"))
}

fn comment_indent<'a>(document: Javadoc<'a>, code: &'a str, options: &Options) -> Cow<'a, str> {
    if let Some(newline) = document.text().find(['\n', '\r']) {
        let line = document.text()[newline..].trim_start_matches(['\n', '\r']);
        let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        return Cow::Borrowed(if document.kind() == JavadocKind::Traditional {
            indent.strip_suffix(' ').unwrap_or(indent)
        } else {
            indent
        });
    }
    let before = &code[..document.span().start as usize];
    let line = &before[before.rfind(['\n', '\r']).map_or(0, |newline| newline + 1)..];
    let rest = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - rest.len()];
    if document.kind() == JavadocKind::Markdown || rest.is_empty() {
        return Cow::Borrowed(indent);
    }
    // The stars line up under the first one, as the formatter prints them.
    let width = text_width(rest, options.indent_width) as usize;
    Cow::Owned(format!("{indent}{:width$}", ""))
}

/// The comment around `content`, whose lines keep their spacing.
fn with_margins<'a>(
    allocator: &'a Allocator,
    unit: &'a CompilationUnit<'a>,
    content: &str,
    kind: JavadocKind,
    options: &Options,
) -> String {
    let javadoc = options.javadoc.expect("snippets are formatted only with Javadoc options");
    let options = Options { javadoc: None, insert_final_newline: false, ..options.clone() };
    let context = JavaFormatContext::new(allocator, unit, &options);
    crate::format_node(allocator, context, |f| match kind {
        JavadocKind::Traditional => {
            let units = content
                .trim_matches('\n')
                .split('\n')
                .map(|line| Unit {
                    break_before: Break::Line,
                    content: UnitContent::Preserved(line.to_string()),
                })
                .collect();
            write_units(units, javadoc, f);
        }
        JavadocKind::Markdown => {
            let blocks =
                content.split('\n').map(|line| Block::PreservedLine(line.to_string())).collect();
            write_markdown(blocks, javadoc, f);
        }
    })
}

/// `comment` with each line after the first starting at `indent`, where host layout put the
/// comment.
fn indented(comment: &str, indent: &str, options: &Options) -> String {
    let newline = std::str::from_utf8(options.line_ending.as_bytes()).expect("ASCII line ending");
    comment.split(newline).collect::<Vec<_>>().join(&format!("{newline}{indent}"))
}

/// Format parsed Java regions, keeping everything outside them intact, or return `None` when
/// nothing changes or the edits would change where javadoc finds a tag.
fn format_content(context: SnippetContext<'_>, content: &str, kind: JavadocKind) -> Option<String> {
    if kind == JavadocKind::Markdown && !content.contains("{@") && !content.contains('`') {
        return None;
    }
    let structure = Structure::new(content, kind);
    let mut literals = structure.verbatim_ranges().to_vec();
    let mut edits = Vec::new();
    if kind == JavadocKind::Markdown {
        let items = Replaced::all(structure.parts());
        for section in sections(content, structure.tags()) {
            let text = &content[section.clone()];
            let arena = Arena::new();
            let replaced = replace_tags(text, &Replaced::within(&items, &section));
            let tree = Tree::parse(&arena, &replaced);
            literals
                .extend(MarkdownParse::new(&tree, text).literal_ranges(&section, structure.tags()));
            let mut blocks = Vec::new();
            code_blocks(context, &tree, tree.root(), &mut blocks);
            // A replaced tag can be in code, which then stays as written.
            blocks.retain(|(range, _)| text[range.clone()] == replaced[range.clone()]);
            edits.extend(blocks.into_iter().map(|(range, block)| {
                (range.start + section.start..range.end + section.start, block)
            }));
        }
    }
    for range in literals {
        let text = &content[range.clone()];
        if let Some(body) = java_body(text) {
            let code = &text[body.clone()];
            if text.starts_with("{@snippet") && has_markup(code) {
                continue;
            }
            let margin = if kind == JavadocKind::Traditional { 3 } else { 4 };
            if let Some(formatted) = format_snippet(context, code, margin) {
                edits.push((
                    range.start + body.start..range.start + body.end,
                    format!("{}\n", code_lines(&formatted, "")),
                ));
            }
        }
    }
    edits.retain(|(range, text)| content[range.clone()] != *text);
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut result = String::with_capacity(content.len());
    let mut cursor = 0;
    for (range, replacement) in edits {
        result.push_str(content.get(cursor..range.start)?);
        result.push_str(&replacement);
        cursor = range.end;
    }
    result.push_str(&content[cursor..]);
    if kind == JavadocKind::Traditional {
        return Some(result);
    }
    // A code line rewritten under its fence's prefix can indent the least-indented line.
    let result = remove_margin(&result);
    Structure::new(&*result, kind).has_tags_of(&structure).then_some(result)
}

/// The body of a standalone snippet or a `<pre>{@code ...}</pre>`.
fn java_body(text: &str) -> Option<Range<usize>> {
    if let Some(attributes) = text.strip_prefix("{@snippet") {
        let colon = unquoted_delimiter(attributes, ':')?;
        let attributes = &attributes[..colon];
        let mut rest = attributes.trim();
        while !rest.is_empty() {
            let name_end = rest.find(|ch: char| ch.is_whitespace() || ch == '=')?;
            let name = &rest[..name_end];
            rest = rest[name_end..].trim_start().strip_prefix('=')?.trim_start();
            let (value, after) = if let Some(quote @ ('\'' | '"')) = rest.chars().next() {
                let end = rest[1..].find(quote)? + 1;
                (&rest[1..end], &rest[end + 1..])
            } else {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                (&rest[..end], &rest[end..])
            };
            if matches!(name, "file" | "class") || (name == "lang" && value != "java") {
                return None;
            }
            rest = after.trim_start();
        }
        let end = balanced_inline_end(text, 0)?;
        let start = "{@snippet".len() + colon + 1;
        // Javadoc reads the body from the line after the colon, skipping only
        // spaces and tabs before it, and rejects a snippet without one.
        let opens_line = text[start..].trim_start_matches([' ', '\t']).starts_with('\n');
        return (end == text.len() && opens_line).then_some(start..end - 1);
    }
    let open_end = unquoted_delimiter(text, '>')? + 1;
    if !text.get(..4).is_some_and(|prefix| prefix.eq_ignore_ascii_case("<pre")) {
        return None;
    }
    let inner = text[open_end..].trim_start();
    let start = text.len() - inner.len();
    if !inner
        .strip_prefix("{@code")
        .is_some_and(|rest| rest.as_bytes().first().is_some_and(u8::is_ascii_whitespace))
    {
        return None;
    }
    let end = balanced_inline_end(text, start)?;
    let close = text[end..].trim().strip_circumfix("</", '>')?.trim_end();
    close.eq_ignore_ascii_case("pre").then_some(start + "{@code".len()..end - 1)
}

fn unquoted_delimiter(text: &str, delimiter: char) -> Option<usize> {
    let mut quoted = None;
    text.char_indices().find_map(|(index, ch)| {
        if Some(ch) == quoted {
            quoted = None;
        } else if quoted.is_none() {
            match ch {
                '\'' | '"' => quoted = Some(ch),
                _ if ch == delimiter => return Some(index),
                _ => {}
            }
        }
        None
    })
}

fn has_markup(code: &str) -> bool {
    robusta_lexer::tokenize(code).comments.iter().any(|comment| {
        let text = comment.span.source_text(code);
        ["@highlight", "@replace", "@link", "@start", "@end"].iter().any(|tag| {
            text.match_indices(tag).any(|(start, tag)| {
                text[start + tag.len()..].chars().next().is_none_or(|ch| !ch.is_ascii_alphabetic())
            })
        })
    })
}

fn code_blocks(
    context: SnippetContext<'_>,
    tree: &Tree<'_>,
    node: &Node<'_>,
    edits: &mut Vec<(Range<usize>, String)>,
) {
    let content = tree.content();
    if let Some(code) = node.as_fenced_code_block()
        && let Some(length) = code.get_opening_fence_length()
        && code
            .get_info()
            .split_whitespace()
            .next()
            .is_none_or(|language| language.eq_ignore_ascii_case("java"))
        && let Some(range) = tree.span(node)
    {
        let prefix = continuation_prefix(content, range.start);
        let margin = 4 + text_width(&prefix, context.options.indent_width) as usize;
        if let Some(formatted) = format_snippet(context, code.get_literal(), margin) {
            let source = &content[range.clone()];
            let opening = source.split('\n').next().unwrap_or_default();
            let fence = &source[..length];
            let body = code_lines(&formatted, &prefix);
            edits.push((range, format!("{opening}{body}\n{prefix}{fence}")));
        }
    }
    for child in children(node) {
        code_blocks(context, tree, child, edits);
    }
}

/// Each line of `code` after a newline and `prefix`, which a blank line keeps without its
/// trailing whitespace; empty code adds no line.
pub(super) fn code_lines(code: &str, prefix: &str) -> String {
    let mut lines = String::new();
    for line in code.lines() {
        lines.push('\n');
        if line.is_empty() {
            lines.push_str(prefix.trim_end());
        } else {
            lines.push_str(prefix);
            lines.push_str(line);
        }
    }
    lines
}

fn snippet_options(options: &Options, margin: usize) -> Options {
    let width =
        options.line_width.value().saturating_sub(u16::try_from(margin).unwrap_or(u16::MAX)).max(1);
    Options {
        line_width: LineWidth::try_from(width).expect("reduced valid width"),
        line_ending: LineEnding::Lf,
        javadoc: None,
        insert_final_newline: false,
        ..options.clone()
    }
}

/// Try compilation units, members, then statements. Wrappers are parsed but never printed.
fn format_snippet(context: SnippetContext<'_>, code: &str, margin: usize) -> Option<String> {
    let SnippetContext { allocator, options } = context;
    let options = snippet_options(options, margin);
    for (prefix, suffix) in [
        ("", ""),
        ("class __Snippet {\n", "\n}"),
        // Only an interface can have a `default` method.
        ("interface __Snippet {\n", "\n}"),
        ("class __Snippet { void __snippet() {\n", "\n} }"),
    ] {
        let source = robusta_parser::Source::from_strs([prefix, code, "\n", suffix], allocator);
        let parsed = source.parse();
        if !parsed.diagnostics.is_empty() {
            continue;
        }
        let root = AstNode::new(&parsed.unit, AstNodes::Dummy);
        if !prefix.is_empty() && !valid_wrapper(&parsed.unit, suffix) {
            continue;
        }
        let mut context =
            crate::formatter::JavaFormatContext::new(allocator, &parsed.unit, &options);
        context.is_snippet = true;
        let formatted = crate::format_node(allocator, context, |f| {
            if prefix.is_empty() {
                root.fmt(f);
                return;
            }
            let CompilationUnitContent::Ordinary(unit) = &parsed.unit.content else {
                unreachable!()
            };
            let mut join = f.join_nodes_with_hardline();
            match &unit.types[0] {
                TypeDeclaration::Interface(interface) => {
                    let interface = AstNode::new(interface.as_ref(), AstNodes::Dummy);
                    join_type_members(&mut join, &interface.body().members());
                }
                TypeDeclaration::Class(class) if suffix == "\n}" => {
                    let class = AstNode::new(class.as_ref(), AstNodes::Dummy);
                    join_type_members(&mut join, &class.body().members());
                }
                TypeDeclaration::Class(class) => {
                    let ClassMember::Method(method) = &class.body.members[0] else {
                        unreachable!()
                    };
                    let block = method.body.as_ref().expect("wrapper body");
                    let block = AstNode::new(block, AstNodes::Dummy);
                    join.entries(block.statements().iter());
                }
                _ => unreachable!(),
            }
            FormatTrailingComments::Comments(f.comments().unprinted_comments()).fmt(f);
        });
        return Some(formatted.trim_end_matches('\n').to_string());
    }
    None
}

fn valid_wrapper(unit: &robusta_ast::CompilationUnit<'_>, suffix: &str) -> bool {
    let length = unit.source_text.len();
    let CompilationUnitContent::Ordinary(unit) = &unit.content else { return false };
    let [wrapper] = &unit.types[..] else { return false };
    if wrapper.span().end as usize != length {
        return false;
    }
    if suffix == "\n}" {
        return true;
    }
    let TypeDeclaration::Class(class) = wrapper else { return false };
    let [ClassMember::Method(method)] = &class.body.members[..] else { return false };
    method.body.as_ref().is_some_and(|body| body.span.end as usize == length - 2)
}
