// Adapted from https://github.com/oxc-project/oxc/blob/ac4785a13909f6db5c986b0a2bc11fc4d8c3cc3c/crates/oxc_diagnostics/src/handlers/theme.rs

use std::{env, ffi::OsString, fmt};

/// Theme used by [`GraphicalReportHandler`](crate::GraphicalReportHandler).
///
/// Use one of the predefined constructors below.
#[derive(Debug, Clone)]
pub struct GraphicalTheme {
    pub(super) characters: ThemeCharacters,
    pub(super) styles: ThemeStyles,
}

impl GraphicalTheme {
    /// Chooses a graphical theme for a report written to a stream that is or
    /// is not a terminal, under `CI`, `FORCE_COLOR`, and `NO_COLOR`.
    #[must_use]
    pub fn new(is_terminal: bool) -> Self {
        Self::from_env(is_terminal, |name| env::var_os(name))
    }

    fn from_env(is_terminal: bool, var: impl Fn(&str) -> Option<OsString>) -> Self {
        // Assume CI can always print colors.
        let force_color =
            var("CI").is_some() || var("FORCE_COLOR").is_some_and(|value| value != "0");
        if !is_terminal && !force_color {
            return Self::none();
        }
        // https://no-color.org: a `NO_COLOR` that is not empty wins over forced color.
        match var("NO_COLOR") {
            Some(value) if !value.is_empty() => Self::unicode_nocolor(),
            _ => Self::unicode(),
        }
    }

    /// Graphical theme that draws using both RGB ANSI colors and unicode
    /// characters.
    #[must_use]
    pub fn unicode() -> Self {
        Self { characters: ThemeCharacters::unicode(), styles: ThemeStyles::rgb() }
    }

    /// Graphical theme that draws in monochrome, while still using unicode
    /// characters.
    #[must_use]
    pub fn unicode_nocolor() -> Self {
        Self { characters: ThemeCharacters::unicode(), styles: ThemeStyles::none() }
    }

    /// A "basic" graphical theme that skips colors and unicode characters and
    /// just does monochrome ASCII art.
    #[must_use]
    pub fn none() -> Self {
        Self { characters: ThemeCharacters::ascii(), styles: ThemeStyles::none() }
    }

    /// This theme's characters, drawn in monochrome.
    #[must_use]
    pub fn without_color(self) -> Self {
        Self { styles: ThemeStyles::none(), ..self }
    }
}

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_PREFIXES: [&str; 9] = [
    "",
    "\x1b[38;2;225;80;80;1m",
    "\x1b[38;2;244;191;117;1m",
    "\x1b[38;2;106;159;181m",
    "\x1b[38;2;92;157;255;1m",
    "\x1b[2m",
    "\x1b[38;2;246;87;248m",
    "\x1b[38;2;30;201;212m",
    "\x1b[38;2;145;246;111m",
];

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Style {
    Plain,
    Error,
    Warning,
    Info,
    Link,
    LineNumber,
    Highlight1,
    Highlight2,
    Highlight3,
}

impl Style {
    const fn prefix(self) -> &'static str {
        ANSI_PREFIXES[self as usize]
    }

    pub(super) const fn is_plain(self) -> bool {
        matches!(self, Self::Plain)
    }
}

pub(super) struct Styled<T> {
    target: T,
    style: Style,
}

impl<T: fmt::Display> fmt::Display for Styled<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = self.style.prefix();
        f.write_str(prefix)?;
        self.target.fmt(f)?;
        if self.style.is_plain() { Ok(()) } else { f.write_str(ANSI_RESET) }
    }
}

pub(super) trait DiagnosticColorize: Sized {
    fn style(self, style: Style) -> Styled<Self> {
        Styled { target: self, style }
    }
}

impl<T> DiagnosticColorize for T {}

#[derive(Debug, Clone)]
pub(super) struct ThemeStyles {
    pub(super) error: Style,
    pub(super) warning: Style,
    pub(super) advice: Style,
    pub(super) help: Style,
    pub(super) note: Style,
    pub(super) link: Style,
    pub(super) linum: Style,
    pub(super) highlights: [Style; 3],
}

impl ThemeStyles {
    fn rgb() -> Self {
        Self {
            error: Style::Error,
            warning: Style::Warning,
            advice: Style::Info,
            help: Style::Info,
            note: Style::Info,
            link: Style::Link,
            linum: Style::LineNumber,
            highlights: [Style::Highlight1, Style::Highlight2, Style::Highlight3],
        }
    }

    fn none() -> Self {
        Self {
            error: Style::Plain,
            warning: Style::Plain,
            advice: Style::Plain,
            help: Style::Plain,
            note: Style::Plain,
            link: Style::Plain,
            linum: Style::Plain,
            highlights: [Style::Plain; 3],
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) struct ThemeCharacters {
    pub(super) hbar: char,
    pub(super) vbar: char,
    pub(super) vbar_break: char,

    pub(super) uarrow: char,
    pub(super) rarrow: char,

    pub(super) ltop: char,
    pub(super) lbot: char,

    pub(super) lcross: char,
    pub(super) rcross: char,

    pub(super) underbar: char,
    pub(super) underline: char,

    pub(super) error: &'static str,
    pub(super) warning: &'static str,
    pub(super) advice: &'static str,
}

impl ThemeCharacters {
    const fn unicode() -> Self {
        Self {
            hbar: '─',
            vbar: '│',
            vbar_break: '·',
            uarrow: '▲',
            rarrow: '▶',
            ltop: '╭',
            lbot: '╰',
            lcross: '├',
            rcross: '┤',
            underbar: '┬',
            underline: '─',
            error: "×",
            warning: "⚠",
            advice: "☞",
        }
    }

    const fn ascii() -> Self {
        Self {
            hbar: '-',
            vbar: '|',
            vbar_break: ':',
            uarrow: '^',
            rarrow: '>',
            ltop: ',',
            lbot: '`',
            lcross: '|',
            rcross: '|',
            underbar: '|',
            underline: '^',
            error: "x",
            warning: "!",
            advice: ">",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(is_terminal: bool, env: &[(&str, &str)]) -> &'static str {
        let theme = GraphicalTheme::from_env(is_terminal, |name| {
            env.iter().find(|(key, _)| *key == name).map(|(_, value)| OsString::from(value))
        });
        match (theme.characters == ThemeCharacters::unicode(), theme.styles.error.is_plain()) {
            (true, false) => "unicode",
            (true, true) => "unicode_nocolor",
            (false, true) => "none",
            (false, false) => unreachable!("ASCII characters are never colored"),
        }
    }

    #[test]
    fn a_terminal_or_forced_color_draws_unicode_in_color() {
        assert_eq!(chosen(true, &[]), "unicode");
        assert_eq!(chosen(false, &[]), "none");
        assert_eq!(chosen(false, &[("CI", "")]), "unicode");
        assert_eq!(chosen(false, &[("FORCE_COLOR", "1")]), "unicode");
        assert_eq!(chosen(false, &[("FORCE_COLOR", "0")]), "none");
        assert_eq!(chosen(true, &[("FORCE_COLOR", "0")]), "unicode");
    }

    #[test]
    fn no_color_that_is_not_empty_leaves_the_color_out() {
        assert_eq!(chosen(true, &[("NO_COLOR", "1")]), "unicode_nocolor");
        assert_eq!(chosen(true, &[("NO_COLOR", "0")]), "unicode_nocolor");
        assert_eq!(chosen(true, &[("NO_COLOR", "")]), "unicode");
        assert_eq!(chosen(false, &[("NO_COLOR", "1")]), "none");
        assert_eq!(chosen(false, &[("NO_COLOR", "1"), ("CI", "true")]), "unicode_nocolor");
        assert_eq!(chosen(false, &[("NO_COLOR", "1"), ("FORCE_COLOR", "1")]), "unicode_nocolor");
        assert_eq!(chosen(false, &[("NO_COLOR", ""), ("FORCE_COLOR", "1")]), "unicode");
    }

    #[test]
    fn without_color_keeps_the_characters() {
        let theme = GraphicalTheme::unicode().without_color();
        assert_eq!(theme.characters, ThemeCharacters::unicode());
        assert!(theme.styles.error.is_plain());
        assert_eq!(GraphicalTheme::none().without_color().characters, ThemeCharacters::ascii());
    }
}
