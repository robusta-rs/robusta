use std::env;
use std::io::{self, IsTerminal};
use std::str::FromStr;

use robusta_diagnostics::GraphicalTheme;

/// When human-readable output should contain ANSI color escapes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ColorChoice {
    /// Colorize each output stream that is a terminal, and the `default`
    /// report also where `CI` or `FORCE_COLOR` is set, while `NO_COLOR` is
    /// unset or empty.
    #[default]
    Auto,
    /// Always colorize human-readable output.
    Always,
    /// Never colorize output.
    Never,
}

impl ColorChoice {
    fn style(self, is_terminal: bool, no_color: bool) -> StreamStyle {
        let (color, theme) = match self {
            Self::Auto => (is_terminal && !no_color, GraphicalTheme::new(is_terminal)),
            Self::Always => (true, GraphicalTheme::unicode()),
            Self::Never => (false, GraphicalTheme::new(is_terminal).without_color()),
        };
        StreamStyle { color, theme, links: is_terminal }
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
#[derive(Debug, Clone)]
pub struct StreamStyle {
    /// Add ANSI color escapes to `stylish` reports and `--diff` previews.
    pub color: bool,
    /// How the `default` reporter draws diagnostics.
    pub theme: GraphicalTheme,
    /// Link rule codes to their pages.
    pub links: bool,
}

/// Resolved drawing decisions for the two human-readable output streams.
#[derive(Debug, Clone)]
pub struct ColorPolicy {
    stdout: StreamStyle,
    stderr: StreamStyle,
}

impl ColorPolicy {
    pub fn resolve(choice: ColorChoice) -> Self {
        let no_color = env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        Self {
            stdout: choice.style(io::stdout().is_terminal(), no_color),
            stderr: choice.style(io::stderr().is_terminal(), no_color),
        }
    }

    pub const fn stdout(&self) -> &StreamStyle {
        &self.stdout
    }

    pub const fn stderr(&self) -> &StreamStyle {
        &self.stderr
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

        // Arguments: is_terminal, no_color. The theme follows the environment.
        let style = |choice: ColorChoice, is_terminal, no_color| {
            let style = choice.style(is_terminal, no_color);
            (style.color, style.links)
        };
        assert_eq!(style(ColorChoice::Auto, true, false), (true, true));
        assert_eq!(style(ColorChoice::Auto, true, true), (false, true));
        assert_eq!(style(ColorChoice::Auto, false, false), (false, false));
        assert_eq!(style(ColorChoice::Always, false, true), (true, false));
        assert_eq!(style(ColorChoice::Never, true, false), (false, true));
    }
}
