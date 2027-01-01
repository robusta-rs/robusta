use std::slice;

use robusta_javadoc::{HtmlBlock, JavadocKind, JavadocParts, Tag, parse_javadoc};

use super::blocks::Block;
use super::is_empty_paragraph;
use super::normalize::append_trailing_dot;
use super::wrap::{Flow, FlowKind};

/// Add a period to the summary, the text javadoc shows for the comment in
/// summary tables, when it ends in a letter or digit.
pub fn punctuate_summary(blocks: &mut [Block], kind: JavadocKind, paragraph_html_tags: bool) {
    if let Some((index, atom, end)) = summary_end(blocks, kind, paragraph_html_tags)
        && let Block::Flow(flow) = &mut blocks[index]
    {
        append_trailing_dot(&mut flow.atoms[atom], end);
    }
}

/// Where the summary ends without a period, as a block, atom, and byte
/// offset, or `None` when it ends with one or in text that takes none.
/// Javadoc ends it in text, at a block tag, at a break tag after other
/// content, and in Markdown with the first paragraph.
fn summary_end(
    blocks: &[Block],
    kind: JavadocKind,
    paragraph_html_tags: bool,
) -> Option<(usize, usize, usize)> {
    let markdown = kind == JavadocKind::Markdown;
    let mut end = None;
    let mut text = Vec::new().into_iter();
    let (mut seen, mut after_blank, mut after_text) = (false, false, false);
    for (index, block) in blocks.iter().enumerate() {
        let flow = match block {
            Block::Blank if markdown && seen => return end,
            Block::Blank => {
                after_blank = true;
                continue;
            }
            Block::PreservedLine(line) if markdown && seen && ends_markdown_paragraph(line) => {
                return end;
            }
            // The summary runs on into literal text kept as written.
            Block::PreservedLine(_) => return None,
            // A quote marker ends the paragraph before it.
            Block::Flow(flow) if !flow.quotes.is_empty() => return end,
            Block::Flow(flow) => flow,
        };
        let start = flow.html_start;
        if flow.tag_name().is_some() {
            return end;
        }
        if !flow.starts_in_inline_tag {
            text = hide_tags_and_declarations(flow, &blocks[index + 1..], kind).into_iter();
        }
        let atoms = text.by_ref().take(flow.atoms.len()).collect::<Vec<_>>();
        let block_element = paragraph_html_tags && flow.starts_with_block_element();
        if paragraph_html_tags {
            // Layout drops an empty `<p>` and starts a paragraph after a blank line with one.
            if is_empty_paragraph(flow) {
                continue;
            }
            let starts_paragraph = start.is_none() && after_blank && after_text && !block_element;
            if seen && starts_paragraph && !flow.starts_in_inline_tag {
                return end;
            }
        }
        let editable =
            flow.kind == FlowKind::Prose && matches!(start, None | Some(HtmlBlock::Paragraph));
        // Layout drops a `<p>` before block HTML.
        let dropped = usize::from(block_element && start == Some(HtmlBlock::Paragraph));
        for (atom_index, atom) in atoms.iter().enumerate().skip(dropped) {
            let mut from = 0;
            loop {
                let tag = break_tag(atom, from);
                let text_end = tag.map_or(atom.len(), |(tag_start, _)| tag_start);
                if text_end > from {
                    if ends_summary(&atom[from..text_end]) {
                        return None;
                    }
                    let verbatim = text_end == atom.len()
                        && atom_index + 1 == atoms.len()
                        && flow.ends_verbatim;
                    seen = true;
                    end = (editable && !verbatim).then_some((index, atom_index, text_end));
                }
                let Some((_, tag_end)) = tag else { break };
                if seen {
                    return end;
                }
                from = tag_end;
            }
        }
        after_text = flow.html_end.is_none() && start != Some(HtmlBlock::Preformatted);
        after_blank = false;
    }
    end
}

/// The atoms of `flow` and the text of the blocks in `next` that continue its last inline tag or
/// markup declaration, with each of them replaced by as many `_`, since it holds no break.
/// Javadoc ends the summary at `{@return` and `{@summary`, which stay.
fn hide_tags_and_declarations(flow: &Flow, next: &[Block], kind: JavadocKind) -> Vec<String> {
    let next_lines = next
        .iter()
        .map_while(|block| match block {
            Block::Blank => Some(&[][..]),
            Block::PreservedLine(line) => Some(slice::from_ref(line)),
            Block::Flow(flow) => flow.starts_in_inline_tag.then_some(&flow.atoms[..]),
        })
        .flatten();
    let mut text =
        flow.atoms.iter().chain(next_lines).map(String::as_str).collect::<Vec<_>>().join("\n");
    let JavadocParts { tags, markup_declarations, attribute_values, .. } =
        parse_javadoc(&text, kind);
    for range in tags.iter().map(Tag::range).chain(markup_declarations).chain(attribute_values) {
        if !is_summary_tag(&text[range.clone()]) {
            // A CDATA section is text, in which a sentence can end.
            let is_text = text[range.clone()].starts_with("<![CDATA[");
            let hidden = text[range.clone()].bytes().map(|byte| match byte {
                b'\n' => '\n',
                b'.' | b' ' | b'\t' if is_text => char::from(byte),
                _ => '_',
            });
            let hidden = hidden.collect::<String>();
            text.replace_range(range, &hidden);
        }
    }
    text.split('\n').map(str::to_string).collect()
}

/// Whether `text` starts with `{@return` or `{@summary`.
fn is_summary_tag(text: &str) -> bool {
    text.strip_prefix("{@").is_some_and(|name| {
        let name = name.split(|ch: char| ch.is_whitespace() || ch == '}').next();
        matches!(name, Some("return" | "summary"))
    })
}

/// Whether javadoc ends the summary in `text`: at a period before white space
/// or at the end, or at `{@return` or `{@summary`.
fn ends_summary(text: &str) -> bool {
    text.match_indices(['.', '{']).any(|(start, _)| {
        is_summary_tag(&text[start..])
            || text[start..].strip_prefix('.').is_some_and(|after| {
                after.bytes().next().is_none_or(|byte| byte.is_ascii_whitespace())
            })
    })
}

/// The next complete `<p>`, `<pre>`, or heading tag in `atom` from byte
/// `from`, opening or closing, as its start and end offsets.
fn break_tag(atom: &str, from: usize) -> Option<(usize, usize)> {
    let mut search = from;
    while let Some(offset) = atom[search..].find('<') {
        let start = search + offset;
        let rest = &atom[start + 1..];
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        let name_len = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
        let name = &rest[..name_len];
        let named = ["p", "pre", "h1", "h2", "h3", "h4", "h5", "h6"]
            .iter()
            .any(|tag| name.eq_ignore_ascii_case(tag));
        let after_name = &rest[name_len..];
        if named
            && after_name.starts_with(|ch: char| ch == '>' || ch == '/' || ch.is_whitespace())
            && let Some(close) = after_name.find('>')
        {
            return Some((start, atom.len() - after_name.len() + close + 1));
        }
        search = start + 1;
    }
    None
}

/// Whether javadoc ends a Markdown paragraph before `line`: it starts, after
/// at most three spaces, with a list, heading, thematic break, or block quote
/// marker.
fn ends_markdown_paragraph(line: &str) -> bool {
    let marker = line.trim_start_matches(' ');
    line.len() - marker.len() <= 3 && marker.starts_with(['-', '+', '*', '#', '=', '_', '>'])
}
