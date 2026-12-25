//! Diagnostic-level rendering: everything except the source snippets.
//!
//! [`render_report`](GraphicalReportHandler::render_report) is the entry point.
//! It renders the title, hands off to
//! [`render_snippets`](GraphicalReportHandler::render_snippets), then renders
//! the help/note footer. Each block of prose is wrapped to the terminal width
//! using the shared [`wrap_options`](GraphicalReportHandler::wrap_options)
//! helper.

use std::fmt::{self, Write as _};

use cow_utils::CowUtils;
use smallvec::SmallVec;

use super::{
    handler::{GraphicalReportHandler, LinkStyle},
    text::{escape_invisible, escape_invisible_prose},
};
use crate::{Diagnostic, Severity, handlers::theme::DiagnosticColorize, source_impls::SpanScanner};

struct TitleBuffer(SmallVec<[u8; 128]>);

impl TitleBuffer {
    fn new() -> Self {
        Self(SmallVec::new())
    }

    fn as_str(&self) -> &str {
        // SAFETY: writes only append valid UTF-8.
        unsafe { std::str::from_utf8_unchecked(&self.0) }
    }
}

impl fmt::Write for TitleBuffer {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

impl GraphicalReportHandler {
    /// Render a [`Diagnostic`].
    ///
    /// # Errors
    ///
    /// Returns an error when writing the rendered report fails.
    pub fn render_report(
        &self,
        f: &mut impl fmt::Write,
        diagnostic: &dyn Diagnostic,
    ) -> fmt::Result {
        let source = diagnostic.source_code();
        let mut scanner = source.map(|source| SpanScanner::new(source.data(), 1, 1));
        let source_name = source.and_then(|source| source.name());
        self.render_report_with_scanner(f, diagnostic, scanner.as_mut(), source_name)
    }

    /// Render [`Diagnostic`]s in order, reusing line indexes for shared sources.
    ///
    /// # Errors
    ///
    /// Returns an error when writing the rendered reports fails.
    pub fn render_reports<'a>(
        &self,
        f: &mut impl fmt::Write,
        diagnostics: impl IntoIterator<Item = &'a dyn Diagnostic>,
    ) -> fmt::Result {
        let mut scanner: Option<SpanScanner<'a>> = None;
        for diagnostic in diagnostics {
            let source = diagnostic.source_code();
            match source {
                Some(source)
                    if scanner.as_ref().is_some_and(|scanner| scanner.is_for(source.data())) => {}
                Some(source) => scanner = Some(SpanScanner::new(source.data(), 1, 1)),
                None => scanner = None,
            }
            let source_name = source.and_then(|source| source.name());
            self.render_report_with_scanner(f, diagnostic, scanner.as_mut(), source_name)?;
        }
        Ok(())
    }

    fn render_report_with_scanner(
        &self,
        f: &mut impl fmt::Write,
        diagnostic: &dyn Diagnostic,
        scanner: Option<&mut SpanScanner<'_>>,
        source_name: Option<&str>,
    ) -> fmt::Result {
        writeln!(f)?;
        self.render_title(f, diagnostic)?;
        self.render_snippets(f, diagnostic, scanner, source_name)?;
        self.render_footer(f, diagnostic)?;
        Ok(())
    }

    fn render_title(&self, f: &mut impl fmt::Write, diagnostic: &dyn Diagnostic) -> fmt::Result {
        let (severity_style, severity_icon) = match diagnostic.severity() {
            Some(Severity::Error) | None => (self.theme.styles.error, &self.theme.characters.error),
            Some(Severity::Warning) => (self.theme.styles.warning, &self.theme.characters.warning),
            Some(Severity::Advice) => (self.theme.styles.advice, &self.theme.characters.advice),
        };

        let width = self.termwidth.saturating_sub(2);

        let mut message = TitleBuffer::new();
        write!(message, "{diagnostic}")?;
        let message = escape_invisible_prose(message.as_str());
        let code = diagnostic.code();
        let code = code.as_deref().map(escape_invisible);
        let mut title = TitleBuffer::new();
        match (self.links, diagnostic.url(), code) {
            (LinkStyle::Link, Some(url), Some(code)) => {
                // magic unicode escape sequences to make the terminal print a hyperlink
                const CTL: &str = "\u{1b}]8;;";
                const END: &str = "\u{1b}]8;;\u{1b}\\";
                let url = escape_invisible(&url);
                let code = code.style(severity_style);
                let message = message.style(severity_style);
                write!(title, "{CTL}{url}\u{1b}\\{code}{END}: {message}")?;
            }
            (_, _, Some(code)) if severity_style.is_plain() => {
                write!(title, "{code}: {message}")?;
            }
            (_, _, Some(code)) => {
                write!(title, "{}", format_args!("{code}: {message}").style(severity_style))?;
            }
            _ if severity_style.is_plain() => title.write_str(&message)?,
            _ => write!(title, "{}", message.style(severity_style))?,
        }
        let title = title.as_str();
        if !title.contains('\n')
            && severity_icon.len().saturating_add(title.len()).saturating_add(3) <= width
        {
            f.write_str("  ")?;
            if severity_style.is_plain() {
                f.write_str(severity_icon)?;
            } else {
                write!(f, "{}", severity_icon.style(severity_style))?;
            }
            f.write_char(' ')?;
            f.write_str(title.trim_end_matches(' '))?;
        } else {
            // No-color themes skip the styling path entirely.
            let (initial_indent, rest_indent) = if severity_style.is_plain() {
                (format!("  {severity_icon} "), format!("  {} ", self.theme.characters.vbar))
            } else {
                (
                    format!("  {} ", severity_icon.style(severity_style)),
                    format!("  {} ", self.theme.characters.vbar.style(severity_style)),
                )
            };
            let opts = Self::wrap_options(width, &initial_indent, &rest_indent);
            Self::write_fill(f, title, opts)?;
        }
        f.write_char('\n')?;

        Ok(())
    }

    fn render_footer(&self, f: &mut impl fmt::Write, diagnostic: &dyn Diagnostic) -> fmt::Result {
        if let Some(help) = diagnostic.help() {
            const PREFIX: &str = "  help: ";
            let help = escape_invisible_prose(&help);
            let width = self.termwidth.saturating_sub(4);
            if memchr::memchr(b'\n', help.as_bytes()).is_none()
                && PREFIX.len().saturating_add(help.len()) <= width
            {
                if self.theme.styles.help.is_plain() {
                    f.write_str(PREFIX)?;
                } else {
                    write!(f, "{}", PREFIX.style(self.theme.styles.help))?;
                }
                f.write_str(help.trim_end_matches(' '))?;
            } else {
                let initial_indent = PREFIX.style(self.theme.styles.help).to_string();
                let opts = Self::wrap_options(width, &initial_indent, "        ");
                Self::write_fill(f, &help, opts)?;
            }
            f.write_char('\n')?;
        }
        if let Some(note) = diagnostic.note() {
            let note = escape_invisible_prose(&note);
            // Renders as:
            //   note: This is a note about the error
            let width = self.termwidth.saturating_sub(4);
            let initial_indent = "  note: ".style(self.theme.styles.note).to_string();
            let opts = Self::wrap_options(width, &initial_indent, "           ");
            Self::write_fill(f, &note, opts)?;
            f.write_char('\n')?;
        }
        Ok(())
    }

    /// Builds the [`textwrap::Options`] shared by every wrapped block.
    fn wrap_options<'a>(
        width: usize,
        initial_indent: &'a str,
        subsequent_indent: &'a str,
    ) -> textwrap::Options<'a> {
        textwrap::Options::new(width)
            .initial_indent(initial_indent)
            .subsequent_indent(subsequent_indent)
    }

    fn write_fill(f: &mut impl fmt::Write, text: &str, opts: textwrap::Options<'_>) -> fmt::Result {
        if Self::fits_on_line(text, &opts) {
            f.write_str(opts.initial_indent)?;
            f.write_str(text.trim_end_matches(' '))
        } else if text.contains("<U+") {
            let text = Self::allow_breaks_before_code_points(text, &opts);
            f.write_str(&textwrap::fill(&text, opts).cow_replace('\u{200b}', ""))
        } else {
            f.write_str(&textwrap::fill(text, opts))
        }
    }

    /// Puts a zero width space before each code point in a word wider than a
    /// line, so that `textwrap` breaks the word there and not inside the code
    /// point. Escaped text has no zero width space of its own.
    fn allow_breaks_before_code_points(text: &str, opts: &textwrap::Options<'_>) -> String {
        let width = opts.width.saturating_sub(Self::display_width(opts.subsequent_indent));
        let mut result = String::with_capacity(text.len());
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                result.push('\n');
            }
            for word in opts.word_separator.find_words(line) {
                if word.width > width {
                    result.push_str(&word.cow_replace("<U+", "\u{200b}<U+"));
                    // `textwrap` ignores the last break of a line that ends in `-`.
                    result.push('\u{200b}');
                } else {
                    result.push_str(&word);
                }
                result.push_str(word.whitespace);
            }
        }
        result
    }

    /// Skip word separation and optimal-fit layout when the text demonstrably
    /// fits on its first line. `textwrap` only provides this fast path without
    /// indentation, while every diagnostic block has an initial indent.
    #[cfg(test)]
    fn fill(text: &str, opts: textwrap::Options<'_>) -> String {
        if Self::fits_on_line(text, &opts) {
            let text = text.trim_end_matches(' ');
            let mut result = String::with_capacity(opts.initial_indent.len() + text.len());
            result.push_str(opts.initial_indent);
            result.push_str(text);
            return result;
        }
        textwrap::fill(text, opts)
    }

    fn fits_on_line(text: &str, opts: &textwrap::Options<'_>) -> bool {
        if memchr::memchr(b'\n', text.as_bytes()).is_some() {
            return false;
        }

        // UTF-8 byte length is an upper bound on terminal display width,
        // including for ANSI escape sequences. Avoid both width scans when
        // even that conservative bound fits.
        opts.initial_indent.len().saturating_add(text.len()) <= opts.width || {
            let available = opts.width.saturating_sub(Self::display_width(opts.initial_indent));
            Self::display_width(text) <= available
        }
    }

    /// Compute terminal width bytewise for ASCII, including the CSI and OSC
    /// escape sequences recognized by `textwrap`. Unicode retains its full
    /// width calculation.
    fn display_width(text: &str) -> usize {
        if !text.is_ascii() {
            return textwrap::core::display_width(text);
        }

        let bytes = text.as_bytes();
        let mut width = 0;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'\x1b' {
                width += usize::from((b' '..=b'~').contains(&bytes[i]));
                i += 1;
                continue;
            }

            i += 1;
            let Some(&kind) = bytes.get(i) else { break };
            i += 1;
            match kind {
                b'[' => {
                    while i < bytes.len() {
                        let byte = bytes[i];
                        i += 1;
                        if (b'@'..=b'~').contains(&byte) {
                            break;
                        }
                    }
                }
                b']' => {
                    while i < bytes.len() {
                        if bytes[i] == b'\x07' {
                            i += 1;
                            break;
                        }
                        if bytes[i] == b'\x1b' && bytes.get(i + 1) == Some(&b'\\') {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                _ => {}
            }
        }
        width
    }
}

#[cfg(test)]
mod tests {
    use robusta_span::Span;

    use super::*;
    use crate::{
        Error, GraphicalTheme, NamedSource, RobustaDiagnostic, SourceCode,
        handlers::graphical::text::is_invisible,
        reporter::{Info, InfoPosition},
    };

    #[test]
    fn invisible_characters_are_code_points_in_every_report_field() {
        const RAW: &str =
            "\u{1b}[2J\u{1b}]0;title\u{7}\u{8}\0\u{7f}\u{85}\u{200b}\u{2028}\u{e0001}";
        const VISIBLE: &str = "<U+001B>[2J<U+001B>]0;title<U+0007><U+0008><U+0000><U+007F><U+0085>\
                               <U+200B><U+2028><U+E0001>";
        let source = NamedSource::new(format!("{RAW}.java"), format!("{RAW}\nx"));
        let diagnostic = RobustaDiagnostic::error(RAW)
            .with_help(RAW)
            .with_note(RAW)
            .with_labels([
                Span::new(0, 1).primary_label(format!("{RAW}\n{RAW}")),
                Span::new(0, u32::try_from(source.data().len()).unwrap())
                    .primary_label(format!("{RAW}\n{RAW}")),
            ])
            .with_source_code(source);
        for theme in [GraphicalTheme::none(), GraphicalTheme::unicode()] {
            let colored = !theme.styles.error.is_plain();
            let handler = GraphicalReportHandler::new_themed(theme);
            let mut output = String::new();
            handler.render_report(&mut output, diagnostic.as_ref()).unwrap();
            assert_eq!(output.matches(VISIBLE).count(), 9, "{output:?}");
            assert_eq!(output.contains('\u{1b}'), colored);
            // Only renderer-owned SGR styles may reach the terminal.
            let mut chars = output.chars();
            while let Some(c) = chars.next() {
                if c == '\u{1b}' {
                    assert_eq!(chars.next(), Some('['));
                    for c in chars.by_ref() {
                        if c == 'm' {
                            break;
                        }
                        assert!(c.is_ascii_digit() || c == ';');
                    }
                } else {
                    assert!(!is_invisible(c) || c == '\n', "{output:?}");
                }
            }
        }
    }

    #[test]
    fn invisible_characters_do_not_move_or_shorten_underlines() {
        for (text, start, end, expected) in [
            (
                "/* \u{8}\u{8}\u{8} */ int y = ;",
                14,
                15,
                "   :                                    ^",
            ),
            ("import java.util.Li\u{1b}cst;", 17, 23, "   :                  ^^^^^^^^^^^^^"),
            ("\u{85}\tX", 3, 4, "   :             ^"),
            (
                "a\u{7}\u{1b}\u{200b}\u{2028}\u{fe0f}\u{e0001}bc",
                16,
                17,
                "   :                                                   ^",
            ),
            ("\u{2764}\u{fe0f}x", 6, 7, "   :          ^"),
        ] {
            let diagnostic = RobustaDiagnostic::error("problem")
                .with_label(Span::new(start, end))
                .with_source_code(NamedSource::new("Example.java", text));
            let mut output = String::new();
            GraphicalReportHandler::new_themed(GraphicalTheme::none())
                .render_report(&mut output, diagnostic.as_ref())
                .unwrap();
            assert!(output.lines().any(|line| line == expected), "{output:?}");
        }
    }

    #[test]
    fn the_header_counts_characters_as_other_reports_do() {
        let source = "class B {\n  void f() { String s = \"ééé\"; int unused = 1; }\n}\n";
        let start = u32::try_from(source.find("unused").unwrap()).unwrap();
        let diagnostic = RobustaDiagnostic::error("problem")
            .with_label(Span::sized(start, 6))
            .with_source_code(NamedSource::new("B.java", source));
        let mut output = String::new();
        GraphicalReportHandler::new_themed(GraphicalTheme::none())
            .render_report(&mut output, diagnostic.as_ref())
            .unwrap();
        assert!(output.contains(",-[B.java:2:36]"), "{output}");
        assert_eq!(Info::new(&diagnostic).start, InfoPosition { line: 2, column: 36 });
    }

    #[test]
    fn code_points_are_wrapped_at_their_printed_width() {
        let diagnostic = RobustaDiagnostic::error("\u{85} \u{85} \u{85}")
            .with_label(Span::new(0, 0))
            .with_help("\u{85} \u{85} \u{85}")
            .with_note("\u{85} \u{85} \u{85}");
        let mut output = String::new();
        GraphicalReportHandler::new_themed(GraphicalTheme::none())
            .with_width(24)
            .render_report(&mut output, &diagnostic)
            .unwrap();
        assert_eq!(output.matches("<U+0085>").count(), 9);
        assert!(output.lines().all(|line| line.len() <= 24), "{output}");
        assert!(!output.contains('\u{85}'));
    }

    #[test]
    fn code_points_are_not_split_where_a_word_is_wrapped() {
        let text = format!("name `a\u{3164}b` hides `aa{}b-", "\u{3164}\u{e0001}".repeat(4));
        let diagnostic = RobustaDiagnostic::error(text.clone())
            .with_error_code("rule")
            .with_help(text.clone())
            .with_note(text);
        for theme in [GraphicalTheme::none(), GraphicalTheme::unicode()] {
            for width in [28, 34, 40] {
                let mut output = String::new();
                GraphicalReportHandler::new_themed(theme.clone())
                    .with_width(width)
                    .render_report(&mut output, &diagnostic)
                    .unwrap();
                // A word that fits on a line stays whole.
                assert_eq!(output.matches("`a<U+3164>b`").count(), 3, "{output}");
                assert_eq!(output.matches("<U+3164>").count(), 15, "{output}");
                assert_eq!(output.matches("<U+E0001>").count(), 12, "{output}");
                assert!(!output.contains('\u{200b}'));
                assert!(
                    output.lines().all(|line| textwrap::core::display_width(line) <= width),
                    "{output}"
                );
            }
        }
    }

    #[test]
    fn every_java_line_terminator_starts_a_source_line() {
        const EXPECTED: &str = "
  x uppercase-long-suffix: use uppercase `L` for the long literal suffix
   ,-[Tabs.java:2:13]
 1 | class Tabs {
 2 |     long n = 10l;
   :                ^
 3 | }
   `----
  help: Replace the lowercase suffix with `L`.
";
        // LF, CR LF, a lone CR, then all three in one file.
        for source in [
            "class Tabs {\n\tlong n = 10l;\n}\n",
            "class Tabs {\r\n\tlong n = 10l;\r\n}\r\n",
            "class Tabs {\r\tlong n = 10l;\r}\r",
            "class Tabs {\r\tlong n = 10l;\r\n}\n",
        ] {
            let suffix = u32::try_from(source.find("l;").unwrap()).unwrap();
            let diagnostic = RobustaDiagnostic::error(
                "uppercase-long-suffix: use uppercase `L` for the long literal suffix",
            )
            .with_label(Span::sized(suffix, 1))
            .with_help("Replace the lowercase suffix with `L`.")
            .with_source_code(NamedSource::new("Tabs.java", source));
            let mut output = String::new();
            GraphicalReportHandler::new_themed(GraphicalTheme::none())
                .render_report(&mut output, diagnostic.as_ref())
                .unwrap();
            assert_eq!(output, EXPECTED, "{source:?}");
        }
    }

    #[test]
    fn batch_render_matches_individual_reports() {
        let source = NamedSource::new(
            "Example.java",
            "class Example {\n    int first;\n    int second;\n}\n",
        );
        let other_source = NamedSource::new("Other.java", "class Other {}\n");
        let diagnostics: Vec<Error> = vec![
            RobustaDiagnostic::warn("later")
                .with_label(Span::new(41, 47))
                .with_source_code(source.clone()),
            RobustaDiagnostic::error("multi-label")
                .with_labels([Span::new(6, 13), Span::new(24, 29)])
                .with_source_code(source.clone()),
            RobustaDiagnostic::warn("earlier")
                .with_label(Span::new(24, 29))
                .with_source_code(source),
            RobustaDiagnostic::warn("different source")
                .with_label(Span::new(6, 11))
                .with_source_code(other_source),
            Box::new(RobustaDiagnostic::error("without source").with_label(Span::new(0, 5))),
        ];
        let handler = GraphicalReportHandler::new_themed(GraphicalTheme::none()).with_links(false);

        let mut expected = String::new();
        for diagnostic in &diagnostics {
            handler.render_report(&mut expected, diagnostic.as_ref()).unwrap();
        }

        let mut actual = String::new();
        handler
            .render_reports(
                &mut actual,
                diagnostics.iter().map(|diagnostic| diagnostic.as_ref() as &dyn Diagnostic),
            )
            .unwrap();

        assert_eq!(actual, expected);
    }

    #[test]
    #[cfg_attr(
        miri,
        ignore = "exhaustive equivalence check over safe text wrapping code; interpreting every \
                  textwrap case under Miri takes more than 16 minutes"
    )]
    fn fill_fast_path_matches_textwrap() {
        let texts = [
            "",
            "short diagnostic",
            "trailing spaces   ",
            "  leading spaces",
            "two  inner  spaces",
            "Café 火",
            "combining e\u{301}",
            "emoji 🐂",
            "\u{1b}[31mstyled text\u{1b}[0m",
            "\u{1b}]8;;https://example.com\u{1b}\\linked\u{1b}]8;;\u{1b}\\",
            "\u{1b}]0;title\u{7}visible",
            "control\tcharacters\u{7}",
            "incomplete \u{1b}[31",
            "first\nsecond",
        ];
        for width in 0..32 {
            for initial_indent in ["", "  ", "  help: ", "\u{1b}[31m  × \u{1b}[0m"] {
                for text in texts {
                    let opts = textwrap::Options::new(width)
                        .initial_indent(initial_indent)
                        .subsequent_indent("    ");
                    assert_eq!(
                        GraphicalReportHandler::fill(text, opts.clone()),
                        textwrap::fill(text, opts.clone()),
                        "width={width}, indent={initial_indent:?}, text={text:?}"
                    );
                    let mut output = String::new();
                    GraphicalReportHandler::write_fill(&mut output, text, opts.clone()).unwrap();
                    assert_eq!(
                        output,
                        textwrap::fill(text, opts),
                        "streaming: width={width}, indent={initial_indent:?}, text={text:?}"
                    );
                }
            }
        }
    }
}
