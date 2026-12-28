// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_diagnostics/src/handlers/json.rs

use std::fmt::{self, Write};

use crate::{Severity, protocol::Diagnostic, source_impls::SpanScanner};

/// Renders diagnostics as machine-readable JSON.
#[derive(Debug, Clone, Default)]
pub struct JSONReportHandler;

impl JSONReportHandler {
    /// Create a new [`JSONReportHandler`]. There are no customization
    /// options.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

struct Escape<'a>(&'a str);

impl fmt::Display for Escape<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for character in self.0.chars() {
            match character {
                '\\' => f.write_str(r"\\")?,
                '"' => f.write_str(r#"\""#)?,
                '\r' => f.write_str(r"\r")?,
                '\n' => f.write_str(r"\n")?,
                '\t' => f.write_str(r"\t")?,
                '\u{08}' => f.write_str(r"\b")?,
                '\u{0c}' => f.write_str(r"\f")?,
                '\u{00}'..='\u{1f}' => write!(f, r"\u{:04x}", character as u32)?,
                _ => f.write_char(character)?,
            }
        }
        Ok(())
    }
}

const fn escape(input: &'_ str) -> Escape<'_> {
    Escape(input)
}

impl JSONReportHandler {
    /// Render a [`Diagnostic`]. `scanner` keeps the line index for the next
    /// diagnostic of the same source.
    ///
    /// # Errors
    ///
    /// Returns an error when writing the rendered report fails.
    #[expect(clippy::unused_self, reason = "keeps a consistent renderer API")]
    pub fn render_report<'a>(
        &self,
        f: &mut impl fmt::Write,
        diagnostic: &'a dyn Diagnostic,
        scanner: &mut Option<SpanScanner<'a>>,
    ) -> fmt::Result {
        write!(f, r#"{{"message": "{}","#, escape(&diagnostic.to_string()))?;
        if let Some(code) = diagnostic.code() {
            write!(f, r#""code": "{}","#, escape(&code))?;
        }
        let severity = match diagnostic.severity() {
            Some(Severity::Error) | None => "error",
            Some(Severity::Warning) => "warning",
            Some(Severity::Advice) => "advice",
        };
        write!(f, r#""severity": "{severity}","#)?;
        if let Some(url) = diagnostic.url() {
            write!(f, r#""url": "{}","#, escape(&url))?;
        }
        if let Some(help) = diagnostic.help() {
            write!(f, r#""help": "{}","#, escape(&help))?;
        }
        if let Some(note) = diagnostic.note() {
            write!(f, r#""note": "{}","#, escape(&note))?;
        }
        let source = diagnostic.source_code();
        if let Some(source) = source {
            write!(f, r#""filename": "{}","#, escape(source.name().unwrap_or_default()))?;
            if !scanner.as_ref().is_some_and(|scanner| scanner.is_for(source.data())) {
                *scanner = Some(SpanScanner::new(source.data(), 1, 1));
            }
        }
        f.write_str(r#""labels": ["#)?;
        for (index, label) in diagnostic.labels().iter().enumerate() {
            if index > 0 {
                f.write_char(',')?;
            }
            f.write_char('{')?;
            if let Some(label_name) = label.label() {
                write!(f, r#""label": "{}","#, escape(label_name))?;
            }
            f.write_str(r#""span": {"#)?;
            write!(f, r#""offset": {},"#, label.offset())?;
            write!(f, r#""length": {},"#, label.len())?;

            let span = label.span();
            if let Some(source) = source
                && source.data().get(span.start as usize..span.end as usize).is_some()
                && let Some(contents) = scanner.as_mut().and_then(|scanner| scanner.read_span(span))
                && let Some((line, column)) = contents.line_column_at(span.start as usize)
            {
                write!(f, r#""line": {},"#, line + 1)?;
                write!(f, r#""column": {}"#, column + 1)?;
            } else {
                f.write_str(r#""line": null,"column": null"#)?;
            }

            f.write_str("}}")?;
        }
        f.write_str("]}")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use robusta_span::Span;

    use super::{JSONReportHandler, escape};
    use crate::{Error, NamedSource, RobustaDiagnostic};

    #[test]
    fn test_escape() {
        assert_eq!(escape("a\nb").to_string(), r"a\nb");
        assert_eq!(escape("C:\\Robusta").to_string(), r"C:\\Robusta");
        assert_eq!(escape("\u{1b}\"").to_string(), r#"\u001b\""#);
    }

    #[test]
    fn renders_every_part_of_each_diagnostic() {
        let source =
            Arc::new(NamedSource::new(r"src\A.java", "class A {\r\n  é b;\n}\n".to_owned()));
        let diagnostics: [Error; 3] = [
            RobustaDiagnostic::warn("two labels")
                .with_labels([Span::new(16, 17).label("`b` is here"), Span::new(6, 7).into()])
                .with_error_code("demo")
                .with_url("https://robusta.rs/demo")
                .with_help("Fix it.")
                .with_note("Seen \"twice\".")
                .with_source_code(Arc::clone(&source)),
            RobustaDiagnostic::error("no label").with_source_code(source),
            Box::new(RobustaDiagnostic::error("no source").with_label(Span::new(1, 3))),
        ];

        let handler = JSONReportHandler::new();
        let mut scanner = None;
        let mut output = String::new();
        for diagnostic in &diagnostics {
            handler.render_report(&mut output, diagnostic.as_ref(), &mut scanner).unwrap();
            output.push('\n');
        }

        insta::assert_snapshot!(output, @r#"
        {"message": "two labels","code": "demo","severity": "warning","url": "https://robusta.rs/demo","help": "Fix it.","note": "Seen \"twice\".","filename": "src\\A.java","labels": [{"label": "`b` is here","span": {"offset": 16,"length": 1,"line": 2,"column": 5}},{"span": {"offset": 6,"length": 1,"line": 1,"column": 7}}]}
        {"message": "no label","severity": "error","filename": "src\\A.java","labels": []}
        {"message": "no source","severity": "error","labels": [{"span": {"offset": 1,"length": 2,"line": null,"column": null}}]}
        "#);
    }

    #[test]
    fn a_label_outside_the_source_has_no_position() {
        let diagnostic = RobustaDiagnostic::error("problem")
            .with_labels([(10, 10), (10, 11), (6, 50), (40, 50)].map(|(a, b)| Span::new(a, b)))
            .with_source_code("class A {}");

        let mut output = String::new();
        JSONReportHandler::new()
            .render_report(&mut output, diagnostic.as_ref(), &mut None)
            .unwrap();

        insta::assert_snapshot!(output, @r#"{"message": "problem","severity": "error","filename": "","labels": [{"span": {"offset": 10,"length": 0,"line": 1,"column": 11}},{"span": {"offset": 10,"length": 1,"line": null,"column": null}},{"span": {"offset": 6,"length": 44,"line": null,"column": null}},{"span": {"offset": 40,"length": 10,"line": null,"column": null}}]}"#);
    }
}
