#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TokenKind {
    // Names & literals
    Identifier,
    IntLiteral,
    FloatLiteral,
    CharLiteral,
    StringLiteral,

    // Hard keywords
    Underscore,
    Package,
    Import,
    Class,
    Interface,
    Enum,
    Boolean,
    Byte,
    Char,
    Double,
    Float,
    Int,
    Long,
    Short,
    Void,
    Const,
    Goto,
    Public,
    Protected,
    Private,
    Static,
    Final,
    Abstract,
    Native,
    Strictfp,
    Transient,
    Volatile,
    Extends,
    Implements,
    New,
    Super,
    Instanceof,
    Return,
    Throw,
    Assert,
    Try,
    Catch,
    Finally,
    Synchronized,
    If,
    Else,
    Switch,
    Case,
    Default,
    While,
    Do,
    For,
    Break,
    Continue,
    Throws,
    This,
    True,
    False,
    Null,

    // Contextual keywords (JLS §3.9). Ordered as one contiguous block, and kept
    // that way: [`TokenKind::is_contextual_keyword`] is a range check over this
    // span, and scattering these variants turns it into a jump table at every
    // identifier-admission site.
    Exports,
    Module,
    /// First of the three tokens of `non-sealed`, which the parser joins by kind.
    Non,
    Open,
    Opens,
    Permits,
    Provides,
    Record,
    Requires,
    Sealed,
    To,
    Transitive,
    Uses,
    Var,
    When,
    With,
    Yield,

    // Punctuation
    LBrace,     // {
    RBrace,     // }
    LParen,     // (
    RParen,     // )
    LBracket,   // [
    RBracket,   // ]
    Semicolon,  // ;
    Comma,      // ,
    Dot,        // .
    Ellipsis,   // ...
    Question,   // ?
    Colon,      // :
    ColonColon, // ::
    At,         // @

    // Operators
    Assign,     // =
    Plus,       // +
    Minus,      // -
    PlusPlus,   // ++
    MinusMinus, // --
    Arrow,      // ->
    Star,       // *
    Slash,      // /
    Percent,    // %
    Bang,       // !
    Tilde,      // ~
    Amp,        // &
    AmpAmp,     // &&
    Pipe,       // |
    PipePipe,   // ||
    Caret,      // ^
    EqEq,       // ==
    BangEq,     // !=
    Lt,         // <
    Gt,         // > (never merged; the parser assembles `>>`-family operators)
    LtEq,       // <=
    GtEq,       // >=
    LtLt,       // <<
    LtLtEq,     // <<=
    PlusEq,     // +=
    MinusEq,    // -=
    StarEq,     // *=
    SlashEq,    // /=
    PercentEq,  // %=
    AmpEq,      // &=
    PipeEq,     // |=
    CaretEq,    // ^=

    /// Recovery placeholder for an unexpected character.
    Unknown,
    /// Whitespace, line breaks, and comments, which [`tokenize`](crate::tokenize) leaves out.
    Skip,
    /// End of input.
    Eof,
}

impl TokenKind {
    /// The kind the lexer gives the word `text`: a keyword's, or
    /// [`TokenKind::Identifier`].
    pub fn match_keyword(text: &str) -> Self {
        crate::keyword::match_keyword(text.as_bytes())
    }

    /// The token as a diagnostic names it: its spelling where it has one, otherwise what it is.
    pub const fn to_str(self) -> &'static str {
        match self {
            Self::Identifier => "identifier",
            Self::IntLiteral => "integer literal",
            Self::FloatLiteral => "floating-point literal",
            Self::CharLiteral => "character literal",
            Self::StringLiteral => "string literal",
            Self::Underscore => "_",
            Self::Package => "package",
            Self::Import => "import",
            Self::Class => "class",
            Self::Interface => "interface",
            Self::Enum => "enum",
            Self::Boolean => "boolean",
            Self::Byte => "byte",
            Self::Char => "char",
            Self::Double => "double",
            Self::Float => "float",
            Self::Int => "int",
            Self::Long => "long",
            Self::Short => "short",
            Self::Void => "void",
            Self::Const => "const",
            Self::Goto => "goto",
            Self::Public => "public",
            Self::Protected => "protected",
            Self::Private => "private",
            Self::Static => "static",
            Self::Final => "final",
            Self::Abstract => "abstract",
            Self::Native => "native",
            Self::Strictfp => "strictfp",
            Self::Transient => "transient",
            Self::Volatile => "volatile",
            Self::Extends => "extends",
            Self::Implements => "implements",
            Self::New => "new",
            Self::Super => "super",
            Self::Instanceof => "instanceof",
            Self::Return => "return",
            Self::Throw => "throw",
            Self::Assert => "assert",
            Self::Try => "try",
            Self::Catch => "catch",
            Self::Finally => "finally",
            Self::Synchronized => "synchronized",
            Self::If => "if",
            Self::Else => "else",
            Self::Switch => "switch",
            Self::Case => "case",
            Self::Default => "default",
            Self::While => "while",
            Self::Do => "do",
            Self::For => "for",
            Self::Break => "break",
            Self::Continue => "continue",
            Self::Throws => "throws",
            Self::This => "this",
            Self::True => "true",
            Self::False => "false",
            Self::Null => "null",
            Self::Exports => "exports",
            Self::Module => "module",
            Self::Non => "non",
            Self::Open => "open",
            Self::Opens => "opens",
            Self::Permits => "permits",
            Self::Provides => "provides",
            Self::Record => "record",
            Self::Requires => "requires",
            Self::Sealed => "sealed",
            Self::To => "to",
            Self::Transitive => "transitive",
            Self::Uses => "uses",
            Self::Var => "var",
            Self::When => "when",
            Self::With => "with",
            Self::Yield => "yield",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::Semicolon => ";",
            Self::Comma => ",",
            Self::Dot => ".",
            Self::Ellipsis => "...",
            Self::Question => "?",
            Self::Colon => ":",
            Self::ColonColon => "::",
            Self::At => "@",
            Self::Assign => "=",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::PlusPlus => "++",
            Self::MinusMinus => "--",
            Self::Arrow => "->",
            Self::Star => "*",
            Self::Slash => "/",
            Self::Percent => "%",
            Self::Bang => "!",
            Self::Tilde => "~",
            Self::Amp => "&",
            Self::AmpAmp => "&&",
            Self::Pipe => "|",
            Self::PipePipe => "||",
            Self::Caret => "^",
            Self::EqEq => "==",
            Self::BangEq => "!=",
            Self::Lt => "<",
            Self::Gt => ">",
            Self::LtEq => "<=",
            Self::GtEq => ">=",
            Self::LtLt => "<<",
            Self::LtLtEq => "<<=",
            Self::PlusEq => "+=",
            Self::MinusEq => "-=",
            Self::StarEq => "*=",
            Self::SlashEq => "/=",
            Self::PercentEq => "%=",
            Self::AmpEq => "&=",
            Self::PipeEq => "|=",
            Self::CaretEq => "^=",
            Self::Unknown => "unknown",
            Self::Skip => "skipped",
            Self::Eof => "EOF",
        }
    }

    /// Whether the token is a contextual keyword (JLS §3.9), which may still name things.
    /// Their kinds are one block in the declaration, so this is a range check.
    #[inline]
    pub const fn is_contextual_keyword(self) -> bool {
        (self as u8) >= (Self::Exports as u8) && (self as u8) <= (Self::Yield as u8)
    }

    /// Whether the token is a reserved keyword or a boolean or null literal, none of which may
    /// name things (JLS §3.8). Their kinds are one block in the declaration, as above.
    #[inline]
    pub const fn is_reserved_keyword(self) -> bool {
        (self as u8) >= (Self::Package as u8) && (self as u8) <= (Self::Null as u8)
    }

    /// Whether the token may stand where the grammar expects an identifier, as contextual
    /// keywords do in `int record = 0;` and `void yield() {}`. So may `_`, an ordinary
    /// name until Java 9 (JLS SE 8 §3.8) and an unnamed variable since Java 22 (JLS §14.4).
    #[inline]
    pub const fn is_identifier(self) -> bool {
        matches!(self, Self::Identifier | Self::Underscore) || self.is_contextual_keyword()
    }

    /// Whether the token is a literal (JLS §3.10), including the boolean and
    /// null literals the lexer groups with hard keywords.
    #[inline]
    pub const fn is_literal(self) -> bool {
        matches!(
            self,
            Self::IntLiteral
                | Self::FloatLiteral
                | Self::CharLiteral
                | Self::StringLiteral
                | Self::True
                | Self::False
                | Self::Null
        )
    }

    /// Whether the token is one of Java's eight primitive type keywords.
    /// `void` is not a type in the JLS type grammar.
    #[inline]
    pub const fn is_primitive_type(self) -> bool {
        matches!(
            self,
            Self::Boolean
                | Self::Byte
                | Self::Char
                | Self::Double
                | Self::Float
                | Self::Int
                | Self::Long
                | Self::Short
        )
    }

    /// Whether the token can denote a keyword modifier in some Java grammar
    /// context. Contextual modifiers such as `sealed` remain identifiers.
    #[inline]
    pub const fn is_modifier_kind(self) -> bool {
        matches!(
            self,
            Self::Public
                | Self::Protected
                | Self::Private
                | Self::Abstract
                | Self::Default
                | Self::Static
                | Self::Final
                | Self::Native
                | Self::Strictfp
                | Self::Synchronized
                | Self::Transient
                | Self::Volatile
        )
    }

    /// Whether this single token is a complete assignment operator. The lexer
    /// leaves `>>=` and `>>>=` split for the parser to assemble contextually.
    #[inline]
    pub const fn is_assignment_operator(self) -> bool {
        matches!(
            self,
            Self::Assign
                | Self::PlusEq
                | Self::MinusEq
                | Self::StarEq
                | Self::SlashEq
                | Self::PercentEq
                | Self::AmpEq
                | Self::PipeEq
                | Self::CaretEq
                | Self::LtLtEq
        )
    }

    /// Whether the token participates in the binary-expression grammar. The
    /// lexer leaves `>>` and `>>>` split for the parser to assemble.
    #[inline]
    pub const fn is_binary_operator(self) -> bool {
        matches!(
            self,
            Self::PipePipe
                | Self::AmpAmp
                | Self::Pipe
                | Self::Caret
                | Self::Amp
                | Self::EqEq
                | Self::BangEq
                | Self::Lt
                | Self::Gt
                | Self::LtEq
                | Self::GtEq
                | Self::LtLt
                | Self::Plus
                | Self::Minus
                | Self::Star
                | Self::Slash
                | Self::Percent
                | Self::Instanceof
        )
    }

    /// Whether the token is an increment or decrement operator.
    #[inline]
    pub const fn is_update_operator(self) -> bool {
        matches!(self, Self::PlusPlus | Self::MinusMinus)
    }
}

#[cfg(test)]
mod tests {
    use super::TokenKind::{self, *};

    #[test]
    fn token_kinds_classify_java_grammar_families() {
        assert!(
            [Boolean, Byte, Char, Double, Float, Int, Long, Short]
                .into_iter()
                .all(TokenKind::is_primitive_type)
        );
        assert!(!Void.is_primitive_type());

        assert!(
            [
                Public,
                Protected,
                Private,
                Abstract,
                Default,
                Static,
                Final,
                Native,
                Strictfp,
                Synchronized,
                Transient,
                Volatile,
            ]
            .into_iter()
            .all(TokenKind::is_modifier_kind)
        );
        assert!(!Class.is_modifier_kind());

        assert!(
            [Assign, PlusEq, MinusEq, StarEq, SlashEq, PercentEq, AmpEq, PipeEq, CaretEq, LtLtEq]
                .into_iter()
                .all(TokenKind::is_assignment_operator)
        );
        assert!(!Gt.is_assignment_operator());

        assert!(
            [
                PipePipe, AmpAmp, Pipe, Caret, Amp, EqEq, BangEq, Lt, Gt, LtEq, GtEq, LtLt, Plus,
                Minus, Star, Slash, Percent, Instanceof,
            ]
            .into_iter()
            .all(TokenKind::is_binary_operator)
        );
        assert!(!Assign.is_binary_operator());

        assert!([PlusPlus, MinusMinus].into_iter().all(TokenKind::is_update_operator));
        assert!(!Plus.is_update_operator());
    }

    #[test]
    fn reserved_keywords_are_one_contiguous_block() {
        assert!(
            [Package, Class, Int, Default, Null].into_iter().all(TokenKind::is_reserved_keyword)
        );
        assert!(
            ![Identifier, StringLiteral, Underscore, Exports, Yield, LBrace, Eof]
                .into_iter()
                .any(TokenKind::is_reserved_keyword)
        );
    }

    #[test]
    fn contextual_keywords_are_one_contiguous_block() {
        let block = [
            Exports, Module, Non, Open, Opens, Permits, Provides, Record, Requires, Sealed, To,
            Transitive, Uses, Var, When, With, Yield,
        ];
        for (offset, kind) in block.iter().enumerate() {
            let expected = Exports as u8 + u8::try_from(offset).unwrap();
            assert_eq!(*kind as u8, expected, "{kind:?} is out of the contiguous block");
            assert!(kind.is_contextual_keyword(), "{kind:?}");
            assert!(kind.is_identifier(), "{kind:?}");
        }
        // Nothing outside the block may answer yes.
        assert!(!Identifier.is_contextual_keyword());
        assert!(!Class.is_contextual_keyword());
        assert!(!Null.is_contextual_keyword());
        assert!(!LBrace.is_contextual_keyword());
        assert!(!Class.is_identifier(), "a reserved word may not name things");
        assert!(!Underscore.is_contextual_keyword());
        assert!(Underscore.is_identifier(), "`_` was an ordinary name until Java 9");
    }
}
