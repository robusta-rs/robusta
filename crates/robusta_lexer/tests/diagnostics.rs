//! Lexical errors, each compared as its full message and the source text it labels.
//! `*_never_flagged` tests lex valid input of the same kind and expect no error.

use robusta_ast::CommentKind;
use robusta_lexer::{
    Token,
    TokenKind::{self, *},
    tokenize,
};
use robusta_span::Span;

const NONE: [[&str; 2]; 0] = [];

/// Lex and return the message and the labeled source text of every error.
fn errors(source: &str) -> Vec<[String; 2]> {
    tokenize(source)
        .errors
        .iter()
        .map(|error| {
            [error.message.to_string(), error.primary_span().source_text(source).to_string()]
        })
        .collect()
}

/// Lex and return the token kinds (EOF dropped).
fn kinds(source: &str) -> Vec<TokenKind> {
    let mut kinds: Vec<_> = tokenize(source).tokens.iter().map(|token| token.kind).collect();
    assert_eq!(kinds.pop(), Some(Eof));
    kinds
}

/// Lex and return the source text of every token (EOF dropped).
fn spellings(source: &str) -> Vec<&str> {
    let tokens = tokenize(source).tokens;
    tokens[..tokens.len() - 1].iter().map(|token| token.span.source_text(source)).collect()
}

fn comments(source: &str) -> Vec<&str> {
    tokenize(source).comments.iter().map(|comment| comment.span.source_text(source)).collect()
}

#[test]
fn misplaced_byte_order_mark() {
    for (source, label) in [("class A {}\u{feff}", "\u{feff}"), (r"\uFEFFclass A {}", r"\uFEFF")] {
        assert_eq!(errors(source), [[r"unexpected character '\u{feff}'", label]], "{source}");
        assert!(kinds(source).contains(&Unknown), "{source}");
    }
}

#[test]
fn leading_byte_order_mark_never_flagged() {
    let source = "\u{feff}cl\\u0061ss A {}";
    let tokens = tokenize(source).tokens;
    assert_eq!(errors(source), NONE);
    assert_eq!(kinds(source), [Class, Identifier, LBrace, RBrace]);
    assert_eq!(tokens[0].span, Span::new(3, 13));
    assert_eq!(tokens[0].span.source_text(source), r"cl\u0061ss");
    assert_eq!(tokens.last().unwrap().span, Span::empty(18));
}

#[test]
fn final_sub_never_flagged() {
    for suffix in ["\x1a", r"\u001a", r"\uu001A"] {
        for prefix in ["", "class Z {}", "\u{feff}cl\\u0061ss Z {}\n"] {
            let source = format!("{prefix}{suffix}");
            let result = tokenize(&source);
            assert!(result.errors.is_empty(), "{source:?}: {:?}", result.errors);
            assert_eq!(kinds(&source), kinds(prefix), "{source:?}");
            assert_eq!(
                result.tokens.last().unwrap().span,
                Span::empty(u32::try_from(source.len()).unwrap()),
                "{source:?}"
            );
        }
    }
}

#[test]
fn nonfinal_sub_is_not_an_end_marker() {
    for sub in ["\x1a", r"\u001a"] {
        for following in [" ", "\n", "\r\n", " class Y {}", "\x1a", r"\u000a"] {
            let source = format!("class Z {{}}{sub}{following}");
            assert_eq!(errors(&source), [[r"unexpected character '\u{1a}'", sub]], "{source:?}");
            assert!(kinds(&source).contains(&Unknown), "{source:?}");
        }
    }
}

#[test]
fn sub_inside_an_input_element_is_preserved() {
    for sub in ["\x1a", r"\u001a"] {
        for identifier in [format!("a{sub}b"), format!("a{sub}")] {
            let result = tokenize(&identifier);
            assert!(result.errors.is_empty(), "{identifier:?}: {:?}", result.errors);
            assert_eq!(kinds(&identifier), [Identifier]);
            assert_eq!(spellings(&identifier), [identifier.as_str()]);
            assert_eq!(
                result.identifier_names[&0],
                if identifier.ends_with('b') { "ab" } else { "a" }
            );
        }
        let source = format!("// note{sub}");
        assert_eq!(errors(&source), NONE);
        assert_eq!(comments(&source), [source.as_str()]);
        let source = format!("/* note{sub}");
        assert_eq!(errors(&source), [["unterminated block comment", source.as_str()]]);
        let source = format!("\"note{sub}");
        assert_eq!(errors(&source), [["unterminated string literal", source.as_str()]]);
    }
}

#[test]
fn malformed_integer_literals() {
    assert_eq!(
        errors("long x = 0x;"),
        [["hexadecimal integer literal must contain at least one digit", "0x"]]
    );
    assert_eq!(
        errors("int x = 0b;"),
        [["binary integer literal must contain at least one digit", "0b"]]
    );
    assert_eq!(
        errors("int x = 0b_;"),
        [
            ["underscore must separate digits", "_"],
            ["binary integer literal must contain at least one digit", "0b_"]
        ]
    );
    for source in ["int x = 08;", "int x = 0_18L;"] {
        assert_eq!(errors(source), [["invalid digit in octal integer literal", "8"]], "{source}");
    }
    assert_eq!(errors("int x = 0179;"), [["invalid digit in octal integer literal", "9"]]);
}

#[test]
fn misplaced_underscores_in_numeric_literals() {
    // Every `_` reads the same, so compare the positions of the labels.
    for (source, labels) in [
        ("1_000_000_", &[(9, 10)][..]),
        ("1__", &[(1, 3)]),
        ("0b_101", &[(2, 3)]),
        ("0x_1_L", &[(2, 3), (4, 5)]),
        ("0_", &[(1, 2)]),
        ("1_.0", &[(1, 2)]),
        (".5_", &[(2, 3)]),
        ("1_f", &[(1, 2)]),
        ("2._5e_1", &[(2, 3), (5, 6)]),
        ("0x1_.8_p1_", &[(3, 4), (6, 7), (9, 10)]),
    ] {
        let expected: Vec<_> = labels
            .iter()
            .map(|&(start, end)| ("underscore must separate digits", Span::new(start, end)))
            .collect();
        let errors = tokenize(source).errors;
        let errors: Vec<_> =
            errors.iter().map(|error| (&*error.message, error.primary_span())).collect();
        assert_eq!(errors, expected, "{source}");
        assert_eq!(spellings(source), [source]);
    }
}

#[test]
fn integer_literals_never_flagged() {
    let source = "0 42 1_000 42L 42l 0xCAFE_BABEL 0Xf00d 0777 0_755 0b1010_0101 0B1l";
    assert_eq!(errors(source), NONE);
    assert_eq!(kinds(source), [IntLiteral; 11]);
    assert_eq!(spellings(source), source.split(' ').collect::<Vec<_>>());
}

#[test]
fn malformed_floating_point_literals() {
    assert_eq!(
        errors("double x = 1e+;"),
        [["floating-point exponent must contain at least one digit", "1e+"]]
    );
    assert_eq!(
        errors("double x = 0x1p;"),
        [["binary exponent must contain at least one digit", "0x1p"]]
    );
    assert_eq!(
        errors("double x = 0x1.8;"),
        [["hexadecimal floating-point literal requires a binary exponent", "0x1.8"]]
    );
    for (source, label) in [("double x = 0x.p1;", "0x."), ("double x = 0xp1;", "0x")] {
        assert_eq!(
            errors(source),
            [["hexadecimal floating-point literal must contain at least one digit", label]],
            "{source}"
        );
    }
}

#[test]
fn floating_point_literals_never_flagged() {
    let source = "0.0 1. .5 1e10 1e-10F 6_022e+20D 09.0 0x1p4 0x1.fp3 0x.8P-1d 0x1.FP+2";
    assert_eq!(errors(source), NONE);
    assert_eq!(kinds(source), [FloatLiteral; 11]);
    assert_eq!(spellings(source), source.split(' ').collect::<Vec<_>>());
}

#[test]
fn malformed_character_literals() {
    assert_eq!(errors("char c = '';"), [["empty character literal", "''"]]);
    assert_eq!(
        errors("char c = 'ab';"),
        [["character literal may only contain one character", "'ab'"]]
    );
    assert_eq!(
        errors(r"char c = '\q';"),
        [["invalid escape sequence in character literal", r"\q"]]
    );
    assert_eq!(errors("char c = 'a\n"), [["unterminated character literal", "'a"]]);
    assert_eq!(
        errors(r"char c = '\u000a';"),
        [["unterminated character literal", "'"], ["unterminated character literal", "';"]]
    );
}

#[test]
fn character_literals_never_flagged() {
    let source =
        r"char c = 'a'; char nl = '\n'; char quote = '\''; char oct = '\123'; char u = '\u0061';";
    assert_eq!(errors(source), NONE);
    assert_eq!(kinds(source), [Char, Identifier, Assign, CharLiteral, Semicolon].repeat(5));
}

#[test]
fn unexpected_character() {
    // Identifier-part characters cannot start an identifier.
    for (source, message) in [
        ("٢name", "unexpected character '٢'"),
        ("\u{0301}name", r"unexpected character '\u{301}'"),
        ("\u{0903}name", "unexpected character '\u{0903}'"),
        ("\u{200c}name", r"unexpected character '\u{200c}'"),
        ("\u{0007}name", r"unexpected character '\u{7}'"),
    ] {
        let character = source.strip_suffix("name").unwrap();
        assert_eq!(errors(source), [[message, character]], "{source:?}");
        assert_eq!(kinds(source), [Unknown, Identifier], "{source:?}");
    }

    let source = "class ☃ {}";
    assert_eq!(errors(source), [["unexpected character '☃'", "☃"]]);
    assert_eq!(spellings(source), ["class", "☃", "{", "}"]);
    assert_eq!(kinds(source), [Class, Unknown, LBrace, RBrace]);
}

#[test]
fn identifiers_never_flagged() {
    for identifier in [
        "Café",
        "变量٢",
        "𝒂",
        "ǅname",
        "ʰname",
        "Ⅰname",
        "$price",
        "€price",
        "‿name",
        "a\u{0301}",
        "a\u{0903}",
        "a\u{200c}b",
        "a\u{0007}b",
    ] {
        assert_eq!(errors(identifier), NONE, "{identifier:?}");
        assert_eq!(kinds(identifier), [Identifier], "{identifier:?}");
    }
}

#[test]
fn unterminated_block_comment() {
    let source = "/* unterminated";
    assert_eq!(errors(source), [["unterminated block comment", source]]);
    assert_eq!(comments(source), [source]);
    assert_eq!(tokenize(source).tokens, [Token { kind: Eof, span: Span::empty(15) }]);
}

#[test]
fn comments_never_flagged() {
    let source = "// hi\nclass A {} /* block */";
    assert_eq!(errors(source), NONE);
    assert_eq!(
        tokenize(source).comments.iter().map(|comment| comment.kind).collect::<Vec<_>>(),
        [CommentKind::Line, CommentKind::SingleLineBlock]
    );

    let source = "/**/class A {}";
    assert_eq!(errors(source), NONE);
    assert_eq!(comments(source), ["/**/"]);
    assert_eq!(kinds(source), [Class, Identifier, LBrace, RBrace]);

    let source = "// hi\rclass A {}";
    assert_eq!(errors(source), NONE);
    assert_eq!(comments(source), ["// hi"]);
    assert_eq!(kinds(source), [Class, Identifier, LBrace, RBrace]);

    let source = "// café\nString s = \"café\"; /* café */";
    assert_eq!(errors(source), NONE);
    assert_eq!(comments(source), ["// café", "/* café */"]);
}

#[test]
fn unterminated_string_literal() {
    assert_eq!(errors("\"oops"), [["unterminated string literal", "\"oops"]]);
    for literal in ["\"oops\r", "\"\\\n"] {
        let source = &format!("{literal}class A {{}}");
        let label = literal.trim_end();
        assert_eq!(errors(source), [["unterminated string literal", label]], "{source:?}");
        assert_eq!(kinds(source), [StringLiteral, Class, Identifier, LBrace, RBrace], "{source:?}");
    }
    // A line break ends the string, also when the search for it starts after an escape and
    // passes more than 16 bytes, and also when a quote follows on the next line.
    let tail = "x".repeat(40);
    for terminator in ["\r", "\n", "\r\n"] {
        for escape in ["", "\\t"] {
            let literal = format!("\"{escape}{tail}");
            let source = format!("{literal}{terminator}\";");
            assert_eq!(
                errors(&source),
                [
                    ["unterminated string literal", literal.as_str()],
                    ["unterminated string literal", "\";"]
                ],
                "{source:?}"
            );
            assert_eq!(spellings(&source), [literal.as_str(), "\";"], "{source:?}");
        }
    }
    // A line break on either side of a 16-byte chunk boundary in the first plain run.
    for len in [0, 15, 16, 31, 32] {
        for terminator in ["\r", "\n"] {
            let literal = format!("\"{}", "x".repeat(len));
            let source = format!("{literal}{terminator}x");
            assert_eq!(
                errors(&source),
                [["unterminated string literal", literal.as_str()]],
                "{source:?}"
            );
            assert_eq!(spellings(&source), [literal.as_str(), "x"], "{source:?}");
        }
    }
    let source = "\"\\t\\n";
    assert_eq!(errors(source), [["unterminated string literal", source]]);
    assert_eq!(spellings(source), [source]);
    // `\u000a` becomes a line terminator before the string scanner runs.
    assert_eq!(
        errors(r#"String s = "\u000a";"#),
        [["unterminated string literal", "\""], ["unterminated string literal", "\";"]]
    );
}

#[test]
fn invalid_escape_in_string_literal() {
    for (source, label) in
        [(r#""ab\qc""#, r"\q"), (r#""\u005cq""#, r"\u005cq"), (r#""a\tb\é""#, r"\é")]
    {
        assert_eq!(
            errors(source),
            [["invalid escape sequence in string literal", label]],
            "{source}"
        );
        assert_eq!(kinds(source), [StringLiteral], "{source}");
    }
}

#[test]
fn malformed_unicode_escape() {
    assert_eq!(
        errors(r#""\u00g""#),
        [
            ["invalid escape sequence in string literal", r"\u00"],
            ["invalid Unicode escape", r"\u00"]
        ]
    );
    // The string ends with the line or the file.
    for source in ["\"\\u00\n", "\"\\u00\r", "\"\\u00"] {
        assert_eq!(
            errors(source),
            [["unterminated string literal", "\"\\u00"], ["invalid Unicode escape", r"\u00"]],
            "{source:?}"
        );
    }
}

#[test]
fn string_literals_never_flagged() {
    let source = r#"String s = "hi\"there";"#;
    assert_eq!(errors(source), NONE);
    assert_eq!(kinds(source), [Identifier, Identifier, Assign, StringLiteral, Semicolon]);

    // Quotes and escapes before, at, and after the 16-byte batches the search reads.
    for literal in [
        format!(r#""{}""#, "a".repeat(15)),
        format!(r#""{}""#, "a".repeat(16)),
        format!(r#""{}""#, "a".repeat(40)),
        format!(r#""{}\"{}""#, "é".repeat(10), "b".repeat(20)),
        format!(r#""\t{}\n{}\"{}""#, "a".repeat(20), "b".repeat(16), "c".repeat(30)),
        format!(r#""{}""#, "a".repeat(31)),
        format!(r#""{}""#, "a".repeat(32)),
        format!(r#""{}\t""#, "a".repeat(15)),
        format!(r#""{}\t""#, "a".repeat(16)),
    ] {
        let source = format!("String s = {literal};");
        assert_eq!(errors(&source), NONE, "{source}");
        assert_eq!(spellings(&source), ["String", "s", "=", literal.as_str(), ";"], "{source}");
    }

    // `\\u2126` is an escaped backslash then literal `u2126`, never U+2126.
    let source = r#"String s = "\\u2126";"#;
    assert_eq!(errors(source), NONE);
    assert_eq!(spellings(source), ["String", "s", "=", r#""\\u2126""#, ";"]);
}

#[test]
fn unterminated_text_block() {
    let source = "String s = \"\"\"\nmissing";
    assert_eq!(errors(source), [["unterminated text block", &source[11..]]]);

    let source = "String s = \"\"\"\nnot \"\" closed\\\"\"\"\n";
    assert_eq!(errors(source), [["unterminated text block", &source[11..]]]);
    assert_eq!(spellings(source), ["String", "s", "=", &source[11..]]);
}

#[test]
fn invalid_escape_in_text_block() {
    let source = "String s = \"\"\"\nhello \\q\n\"\"\";";
    assert_eq!(errors(source), [["invalid escape sequence in text block", r"\q"]]);
    assert_eq!(kinds(source), [Identifier, Identifier, Assign, StringLiteral, Semicolon]);
}

#[test]
fn text_blocks_never_flagged() {
    let source = "String s = \"\"\"\nhello\n\"\"\";";
    assert_eq!(errors(source), NONE);
    assert_eq!(spellings(source), ["String", "s", "=", "\"\"\"\nhello\n\"\"\"", ";"]);
    assert_eq!(kinds(source), [Identifier, Identifier, Assign, StringLiteral, Semicolon]);

    // Without a line terminator after it, `"""` is an empty string and then a string.
    let source = r#"String s = """not a text block";"#;
    assert_eq!(errors(source), NONE);
    assert_eq!(
        kinds(source),
        [Identifier, Identifier, Assign, StringLiteral, StringLiteral, Semicolon]
    );

    let source = r#"String s = """
\"""
\
""";"#;
    assert_eq!(errors(source), NONE);
    assert_eq!(kinds(source), [Identifier, Identifier, Assign, StringLiteral, Semicolon]);
    assert_eq!(spellings(source)[3], &source[11..source.len() - 1]);

    let source = r#"String s = """
  Grüße, «"quoted"» ""\t€ 😀 \"""
  """;"#;
    assert_eq!(errors(source), NONE);
    assert_eq!(kinds(source), [Identifier, Identifier, Assign, StringLiteral, Semicolon]);
    assert_eq!(spellings(source)[3], &source[11..source.len() - 1]);
}

// Skip on 32-bit systems: a string longer than `isize::MAX` cannot exist.
#[cfg(target_pointer_width = "64")]
#[test]
fn source_too_long() {
    // `vec![0; n]` allocates zeroed pages without writing 4 GiB, and the
    // length guard rejects the source before any byte is read.
    let bytes = vec![0u8; robusta_lexer::MAX_LEN + 1];
    // SAFETY: a slice consisting entirely of zeros is valid UTF-8.
    let source = unsafe { std::str::from_utf8_unchecked(&bytes) };
    let result = tokenize(source);
    assert_eq!(result.tokens.iter().map(|token| token.kind).collect::<Vec<_>>(), [Eof]);
    assert_eq!(comments(source), [""; 0]);
    assert_eq!(errors(source), [["source length exceeds 4 GiB limit", ""]]);
}
