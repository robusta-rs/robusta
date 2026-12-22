// Adapted from https://github.com/oxc-project/oxc/blob/9c2aca202632ade8ef1a20031aa9a011170a3651/crates/oxc_diagnostics/src/handlers/json.rs

use std::fmt::{self, Write};

use crate::{
    Severity,
    protocol::Diagnostic,
    reporter::{line_column, scanner_for},
    source_impls::SpanScanner,
};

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
    /// Render [`Diagnostic`]s in order as a JSON array, reusing line indexes
    /// for shared sources.
    ///
    /// # Errors
    ///
    /// Returns an error when writing the rendered reports fails.
    pub fn render_reports<'a>(
        &self,
        f: &mut impl fmt::Write,
        diagnostics: impl IntoIterator<Item = &'a dyn Diagnostic>,
    ) -> fmt::Result {
        let mut scanner = None;
        f.write_char('[')?;
        for (index, diagnostic) in diagnostics.into_iter().enumerate() {
            if index > 0 {
                f.write_str(",\n")?;
            }
            self.render_report(f, diagnostic, &mut scanner)?;
        }
        f.write_char(']')
    }

    #[expect(clippy::unused_self, reason = "keeps a consistent renderer API")]
    fn render_report<'a>(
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

            if let Some(source) = source {
                let scanner = scanner_for(scanner, source.data());
                let position = line_column(scanner, label.offset() as usize);
                write!(f, r#""line": {},"#, position.line)?;
                write!(f, r#""column": {}"#, position.column)?;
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
    use crate::{Diagnostic, Error, NamedSource, RobustaDiagnostic, labeled_span, unlabeled_span};

    #[test]
    fn test_escape() {
        assert_eq!(escape("a\nb").to_string(), r"a\nb");
        assert_eq!(escape("C:\\Robusta").to_string(), r"C:\\Robusta");
        assert_eq!(escape("\u{1b}\"").to_string(), r#"\u001b\""#);
    }

    #[test]
    fn renders_every_part_of_each_diagnostic() {
        let source = Arc::new(NamedSource::new("A.java", "class A {\r\n  é b;\n}\n".to_owned()));
        let diagnostics: [Error; 3] = [
            RobustaDiagnostic::warning("two labels", Span::empty(0))
                .with_labels([
                    labeled_span(Span::new(16, 17), "`b` is here"),
                    unlabeled_span(Span::new(6, 7)),
                ])
                .with_error_code("demo")
                .with_url("https://robusta.rs/demo")
                .with_help("Fix it.")
                .with_note("Seen \"twice\".")
                .with_source_code(Arc::clone(&source)),
            RobustaDiagnostic::error("no label", Span::empty(0))
                .with_labels([])
                .with_source_code(source),
            Box::new(RobustaDiagnostic::error("no source", Span::new(1, 3))),
        ];

        let mut output = String::new();
        JSONReportHandler::new()
            .render_reports(
                &mut output,
                diagnostics.iter().map(|diagnostic| diagnostic.as_ref() as &dyn Diagnostic),
            )
            .unwrap();

        insta::assert_snapshot!(output, @r#"
        [{"message": "two labels","code": "demo","severity": "warning","url": "https://robusta.rs/demo","help": "Fix it.","note": "Seen \"twice\".","filename": "A.java","labels": [{"label": "`b` is here","span": {"offset": 16,"length": 1,"line": 2,"column": 5}},{"span": {"offset": 6,"length": 1,"line": 1,"column": 7}}]},
        {"message": "no label","severity": "error","filename": "A.java","labels": []},
        {"message": "no source","severity": "error","labels": [{"span": {"offset": 1,"length": 2,"line": null,"column": null}}]}]
        "#);
    }
}
