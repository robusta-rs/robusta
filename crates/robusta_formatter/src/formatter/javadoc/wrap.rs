use robusta_formatter_core::write;
use robusta_javadoc::{
    HtmlBlock, JavadocKind, block_tag_at, starts_preformatted, starts_with_escape,
};
use robusta_syntax::identifier::is_horizontal_whitespace_char;

use crate::formatter::prelude::*;

use super::html::starts_with_block_element;
use super::markdown::is_delimiter_row;

/// Whether a flow contains leading prose or a block tag and its continuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlowKind {
    Prose,
    BlockTag,
}

/// Atoms separated by breakable spaces; spaces inside an atom stay intact.
///
/// An atom after the first starts with `@` only where it has to start a line: where it is an escape,
/// or the `@deprecated` of an inline tag, which can deprecate the declaration there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Flow {
    pub kind: FlowKind,
    document_kind: JavadocKind,
    pub atoms: Vec<String>,
    /// Indices of the atoms that began a source line, after the first.
    pub line_starts: Vec<usize>,
    /// The columns of the Markdown block quote markers that each line after the first repeats.
    pub quotes: Vec<usize>,
    pub opens_tag: bool,
    /// Whether the description of the Markdown block tag this flow opens ends in a list or a
    /// code block.
    pub ends_in_list_or_code: bool,
    /// The block-level HTML tag that starts this flow.
    pub html_start: Option<HtmlBlock>,
    /// The block-level HTML tag that ends this flow.
    pub html_end: Option<HtmlBlock>,
    /// Whether this flow of a traditional comment continues an inline tag, which block HTML or a
    /// blank line splits.
    pub starts_in_inline_tag: bool,
    /// Whether the first atom begins with code or literal text.
    pub starts_verbatim: bool,
    /// Whether the last atom ends with code or literal text.
    pub ends_verbatim: bool,
    pub pending_space: bool,
    pub pending_line: bool,
}

impl Flow {
    pub fn new(kind: FlowKind, document_kind: JavadocKind) -> Self {
        Self {
            kind,
            document_kind,
            atoms: Vec::new(),
            line_starts: Vec::new(),
            quotes: Vec::new(),
            opens_tag: false,
            ends_in_list_or_code: false,
            html_start: None,
            html_end: None,
            starts_in_inline_tag: false,
            starts_verbatim: false,
            ends_verbatim: false,
            pending_space: false,
            pending_line: false,
        }
    }

    /// The name of the block tag this flow opens, such as `param`.
    pub fn tag_name(&self) -> Option<&str> {
        let atom = self.atoms.first().filter(|_| self.opens_tag)?;
        atom[1..].split(|ch: char| ch.is_whitespace() || matches!(ch, '{' | '<')).next()
    }

    /// Whether the first atom is only the block-level HTML tag that starts this
    /// flow. A tag shares its atom with a word on its line that starts with `@`.
    pub fn starts_with_bare_tag(&self) -> bool {
        self.html_start.is_some()
            && self
                .atoms
                .first()
                .is_some_and(|atom| block_tag_at(atom, 0).is_some_and(|(_, end)| end == atom.len()))
    }

    /// The block-level HTML tag that is the only content of this flow.
    pub fn bare_start_tag(&self) -> Option<HtmlBlock> {
        self.html_start.filter(|_| self.atoms.len() == 1 && self.starts_with_bare_tag())
    }

    /// Whether the text of this paragraph, after any `<p>`, starts with the
    /// tag of a block-level HTML element.
    pub fn starts_with_block_element(&self) -> bool {
        let after_paragraph_tag = self.html_start == Some(HtmlBlock::Paragraph);
        self.atoms
            .get(usize::from(after_paragraph_tag && self.starts_with_bare_tag()))
            .is_some_and(|atom| starts_with_block_element(atom, after_paragraph_tag))
    }

    /// Whether the next text touches an `@deprecated` that starts a line.
    pub fn ends_with_deprecated(&self) -> bool {
        !self.pending_space && self.atoms.last().is_some_and(|atom| atom == "@deprecated")
    }

    pub fn append_normal(&mut self, text: &str) {
        self.append_words(text, false);
    }

    pub fn append_words(&mut self, text: &str, verbatim: bool) {
        let mut start = 0usize;
        for (index, ch) in text.char_indices() {
            if is_horizontal_whitespace_char(ch) {
                self.append_fragment(&text[start..index], verbatim);
                self.pending_space = true;
                start = index + ch.len_utf8();
            }
        }
        self.append_fragment(&text[start..], verbatim);
    }

    pub fn append_verbatim(&mut self, text: &str) {
        self.append_fragment(text, true);
    }

    pub fn append_fragment(&mut self, text: &str, verbatim: bool) {
        if text.is_empty() {
            return;
        }
        let after_start_tag = self.bare_start_tag().is_some();
        if self.atoms.is_empty() {
            self.starts_verbatim = verbatim;
            self.atoms.push(text.to_string());
        } else if (self.pending_line && has_to_start_line(text))
            || ((self.pending_space || after_start_tag)
                && !is_line_start_hazard(text, self.document_kind)
                && !ends_with_inline_tag_name(self.atoms.last().expect("non-empty atom list")))
        {
            if self.pending_line {
                self.line_starts.push(self.atoms.len());
            }
            self.atoms.push(text.to_string());
        } else {
            let previous = self.atoms.last_mut().expect("non-empty atom list");
            if self.pending_space {
                previous.push(' ');
            }
            previous.push_str(text);
        }
        self.ends_verbatim = verbatim;
        self.html_end = None;
        self.pending_space = false;
        self.pending_line = false;
    }
}

/// Keep an inline tag's name, such as `{@link`, with the reference after it.
fn ends_with_inline_tag_name(atom: &str) -> bool {
    atom.rfind("{@").is_some_and(|start| {
        let name = &atom[start + 2..];
        !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphabetic())
    })
}

/// Keep prose from becoming a tag, a Markdown block, or a table's delimiter row after
/// wrapping. Prefix checks deliberately include ambiguous markers rather than risk changing
/// meaning.
pub fn is_line_start_hazard(text: &str, kind: JavadocKind) -> bool {
    if text.starts_with('@') {
        return true;
    }
    if kind != JavadocKind::Markdown {
        return false;
    }
    text.starts_with(['#', '-', '+', '*', '>', '`', '~', '_', '=', '<'])
        || is_delimiter_row(text)
        || text.strip_suffix(['.', ')']).is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// Whether `text`, at the start of a line, has to stay there: an escape, or `@deprecated`, which
/// can deprecate the declaration also in an inline tag, with any block HTML that touches it.
pub fn has_to_start_line(text: &str) -> bool {
    starts_with_escape(text)
        || text.strip_prefix("@deprecated").is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with(is_horizontal_whitespace_char)
                || block_tag_at(rest, 0).is_some()
                || starts_preformatted(rest)
        })
}

/// Fill `atoms` to the line width.
pub(super) fn fill(atoms: Vec<String>, f: &mut JavaFormatter<'_, '_>) {
    if atoms.is_empty() {
        return;
    }
    let atoms = alloc_atoms(atoms, f);
    write_fill(&atoms, f);
}

/// Keep the source lines, split at `line_starts`, when every one fits;
/// otherwise fill as [`fill`] does.
pub(super) fn kept_lines_or_fill(
    atoms: Vec<String>,
    line_starts: &[usize],
    f: &mut JavaFormatter<'_, '_>,
) {
    let atoms = alloc_atoms(atoms, f);
    let mut lines = Vec::with_capacity(line_starts.len() + 1);
    let mut start = 0;
    for &end in line_starts.iter().chain(std::iter::once(&atoms.len())) {
        lines.push(f.allocator().alloc_str(&atoms[start..end].join(" ")));
        start = end;
    }
    let group_id = f.state().group_id("javadoc_kept_lines");
    let kept = format_with(|f| {
        for (index, &line) in lines.iter().enumerate() {
            if index > 0 {
                hard_line_break().fmt(f);
            }
            text(line).fmt(f);
        }
    });
    let filled = format_with(|f| write_fill(&atoms, f));
    let content = format_with(|f| {
        write!(
            f,
            [
                if_group_fits_on_line(&kept).with_group_id(Some(group_id)),
                if_group_breaks(&filled).with_group_id(Some(group_id)),
            ]
        );
    });
    write!(f, [group(&content).with_group_id(Some(group_id)).fits_all_lines(true)]);
}

/// Write `/** Content. */` when it fits on one line, and otherwise the
/// multi-line form with the content filled.
pub(super) fn single_line_or_block(atoms: Vec<String>, f: &mut JavaFormatter<'_, '_>) {
    let atoms = alloc_atoms(atoms, f);
    let filled = format_with(|f| write_fill(&atoms, f));
    let body = format_with(|f| write!(f, [soft_line_break_or_space(), filled]));
    let content = format_with(|f| {
        write!(
            f,
            [
                text("/**"),
                prefix_align(&super::TRADITIONAL_MARKER, &body),
                soft_line_break_or_space(),
                if_group_breaks(&text(" ")),
                text("*/"),
            ]
        );
    });
    write!(f, [group(&content)]);
}

fn alloc_atoms<'ast>(atoms: Vec<String>, f: &JavaFormatter<'_, 'ast>) -> Vec<&'ast str> {
    atoms.into_iter().map(|atom| f.allocator().alloc_str(&atom)).collect()
}

fn write_fill<'ast>(atoms: &[&'ast str], f: &mut JavaFormatter<'_, 'ast>) {
    let mut fill = f.fill();
    for atom in atoms {
        // An escape, such as `@@`, is one only at the start of a line.
        if atom.starts_with('@') {
            fill.entry(&hard_line_break(), &text(atom));
        } else {
            fill.entry(&soft_line_break_or_space(), &text(atom));
        }
    }
    fill.finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prose_keeps_non_breaking_spaces_inside_atoms() {
        for kind in [JavadocKind::Traditional, JavadocKind::Markdown] {
            let mut flow = Flow::new(FlowKind::Prose, kind);
            flow.append_normal("a\u{a0}b c");
            assert_eq!(flow.atoms, ["a\u{a0}b", "c"]);
        }
    }

    #[test]
    fn prose_breaks_only_on_java_horizontal_whitespace() {
        for space in [
            '\u{b}', '\u{85}', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}',
            '\u{2003}', '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}',
            '\u{200a}', '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}',
        ] {
            let atom = format!("{space}a{space}b{space}");
            let mut flow = Flow::new(FlowKind::Prose, JavadocKind::Traditional);
            flow.append_normal(&format!(" \t\u{c}{atom}\t\u{c} c "));
            assert_eq!(flow.atoms, [atom, "c".to_string()]);
        }
    }
}
