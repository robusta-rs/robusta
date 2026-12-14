use std::env;
use std::io::{self, IsTerminal};
use std::str::FromStr;

/// When human-readable output should contain ANSI color escapes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ColorChoice {
    /// Colorize each output stream that is a terminal while `NO_COLOR` is
    /// unset or empty, and the `default` report also where `CI` or
    /// `FORCE_COLOR` is set.
    #[default]
    Auto,
    /// Always colorize human-readable output.
    Always,
    /// Never colorize output.
    Never,
}

impl ColorChoice {
    fn style(self, is_terminal: bool, force_color: bool, no_color: bool) -> StreamStyle {
        let color = match self {
            Self::Auto => is_terminal && !no_color,
            Self::Always => true,
            Self::Never => false,
        };
        let report = if color || (force_color && self == Self::Auto) {
            ReportStyle::GraphicalColor
        } else if is_terminal || force_color {
            ReportStyle::Graphical
        } else {
            ReportStyle::Plain
        };
        StreamStyle { color, report, links: is_terminal }
    }
}

impl FromStr for ColorChoice {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "auto" => Ok(Self::Auto),
            "always" => Ok(Self::Always),
            "never" => Ok(Self::Never),
            other => {
                Err(format!("unknown color choice `{other}` (expected auto, always, or never)"))
            }
        }
    }
}

/// How human-readable output is drawn on one stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamStyle {
    /// Add ANSI color escapes to `stylish` reports and `--diff` previews.
    pub color: bool,
    /// How the `default` reporter draws diagnostics.
    pub report: ReportStyle,
    /// Link rule codes to their pages.
    pub links: bool,
}

/// How the `default` reporter draws diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportStyle {
    /// ASCII art without color.
    Plain,
    /// `×`, `⚠`, and box-drawing lines without color.
    Graphical,
    /// `×`, `⚠`, and box-drawing lines in color.
    GraphicalColor,
}

// Copied from https://github.com/oxc-project/oxc/blob/3db9f297b8aeaf6e7eccff1ba82c348d4c49af7a/crates/oxc_diagnostics/src/handlers/theme.rs
fn force_color() -> bool {
    // Assume CI can always print colors.
    env::var_os("CI").is_some() || env::var_os("FORCE_COLOR").is_some_and(|value| value != "0")
}

/// Resolved drawing decisions for the two human-readable output streams.
#[derive(Debug, Clone, Copy)]
pub struct ColorPolicy {
    stdout: StreamStyle,
    stderr: StreamStyle,
}

impl ColorPolicy {
    pub fn resolve(choice: ColorChoice) -> Self {
        let force_color = force_color();
        let no_color = env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        Self {
            stdout: choice.style(io::stdout().is_terminal(), force_color, no_color),
            stderr: choice.style(io::stderr().is_terminal(), force_color, no_color),
        }
    }

    pub const fn stdout(self) -> StreamStyle {
        self.stdout
    }

    pub const fn stderr(self) -> StreamStyle {
        self.stderr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_choice_parses_known_values_and_resolves_precedence() {
        assert_eq!("auto".parse(), Ok(ColorChoice::Auto));
        assert_eq!("always".parse(), Ok(ColorChoice::Always));
        assert_eq!("never".parse(), Ok(ColorChoice::Never));
        assert!("sometimes".parse::<ColorChoice>().is_err());

        let style = |color, report, links| StreamStyle { color, report, links };
        let (plain, graphical, colored) =
            (ReportStyle::Plain, ReportStyle::Graphical, ReportStyle::GraphicalColor);
        // Arguments: is_terminal, force_color, no_color.
        assert_eq!(ColorChoice::Auto.style(true, false, false), style(true, colored, true));
        assert_eq!(ColorChoice::Auto.style(true, false, true), style(false, graphical, true));
        assert_eq!(ColorChoice::Auto.style(false, false, false), style(false, plain, false));
        assert_eq!(ColorChoice::Auto.style(false, true, true), style(false, colored, false));
        assert_eq!(ColorChoice::Always.style(false, false, true), style(true, colored, false));
        assert_eq!(ColorChoice::Never.style(true, false, false), style(false, graphical, true));
        assert_eq!(ColorChoice::Never.style(false, true, false), style(false, graphical, false));
        assert_eq!(ColorChoice::Never.style(false, false, false), style(false, plain, false));
    }
}
