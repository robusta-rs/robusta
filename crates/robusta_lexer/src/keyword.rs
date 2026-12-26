// Adapted from https://github.com/oxc-project/oxc/blob/36f13e868abfde5d6281e71a31409e9b8ac1e36c/crates/oxc_parser/src/lexer/keyword.rs
//! Classify a scanned identifier as a keyword or [`TokenKind::Identifier`].
//!
//! All keywords but `_` and `synchronized` are 2 to 11 bytes long. For those lengths, in-bounds
//! loads pack the complete spelling into an eight-byte prefix and a three-byte suffix, with the
//! length stored alongside the suffix. A multiply-and-shift hash of the prefix selects one entry
//! in a 256-entry (4 KiB) static table. Each keyword has a unique prefix, so the table lookup can
//! proceed independently of assembling the suffix. Comparing the complete spelling and length
//! rejects non-keywords that hash to the same slot.
//!
//! The table is built at compile time from [`KEYWORDS`]. Compile-time assertions reject collisions
//! and unsupported keyword lengths. Adding a keyword may require a new hash multiplier and an
//! update to the byte-handler table if its first letter currently bypasses keyword lookup.

use crate::TokenKind;

/// Every keyword of 2 to 11 bytes. [`match_keyword`] compares the other two directly.
const KEYWORDS: &[(&str, TokenKind)] = &[
    ("package", TokenKind::Package),
    ("import", TokenKind::Import),
    ("class", TokenKind::Class),
    ("interface", TokenKind::Interface),
    ("enum", TokenKind::Enum),
    ("boolean", TokenKind::Boolean),
    ("byte", TokenKind::Byte),
    ("char", TokenKind::Char),
    ("double", TokenKind::Double),
    ("float", TokenKind::Float),
    ("int", TokenKind::Int),
    ("long", TokenKind::Long),
    ("short", TokenKind::Short),
    ("void", TokenKind::Void),
    ("const", TokenKind::Const),
    ("goto", TokenKind::Goto),
    ("public", TokenKind::Public),
    ("protected", TokenKind::Protected),
    ("private", TokenKind::Private),
    ("static", TokenKind::Static),
    ("final", TokenKind::Final),
    ("abstract", TokenKind::Abstract),
    ("native", TokenKind::Native),
    ("strictfp", TokenKind::Strictfp),
    ("transient", TokenKind::Transient),
    ("volatile", TokenKind::Volatile),
    ("extends", TokenKind::Extends),
    ("implements", TokenKind::Implements),
    ("new", TokenKind::New),
    ("super", TokenKind::Super),
    ("instanceof", TokenKind::Instanceof),
    ("return", TokenKind::Return),
    ("throw", TokenKind::Throw),
    ("assert", TokenKind::Assert),
    ("try", TokenKind::Try),
    ("catch", TokenKind::Catch),
    ("finally", TokenKind::Finally),
    ("if", TokenKind::If),
    ("else", TokenKind::Else),
    ("switch", TokenKind::Switch),
    ("case", TokenKind::Case),
    ("default", TokenKind::Default),
    ("while", TokenKind::While),
    ("do", TokenKind::Do),
    ("for", TokenKind::For),
    ("break", TokenKind::Break),
    ("continue", TokenKind::Continue),
    ("throws", TokenKind::Throws),
    ("this", TokenKind::This),
    ("true", TokenKind::True),
    ("false", TokenKind::False),
    ("null", TokenKind::Null),
    // Contextual keywords (JLS §3.9) use cooked text: `rec\u006frd` is `record`.
    // The parser admits them in identifier positions via `TokenKind::is_identifier`.
    ("exports", TokenKind::Exports),
    ("module", TokenKind::Module),
    ("non", TokenKind::Non),
    ("open", TokenKind::Open),
    ("opens", TokenKind::Opens),
    ("permits", TokenKind::Permits),
    ("provides", TokenKind::Provides),
    ("record", TokenKind::Record),
    ("requires", TokenKind::Requires),
    ("sealed", TokenKind::Sealed),
    ("to", TokenKind::To),
    ("transitive", TokenKind::Transitive),
    ("uses", TokenKind::Uses),
    ("var", TokenKind::Var),
    ("when", TokenKind::When),
    ("with", TokenKind::With),
    ("yield", TokenKind::Yield),
];

#[derive(Clone, Copy)]
struct Entry {
    prefix: u64,
    suffix_and_len: u32,
    kind: TokenKind,
}

const HASH_SEED: u64 = 4_483_991_290_327_824_725;

const fn slot(prefix: u64) -> usize {
    (prefix.wrapping_mul(HASH_SEED) >> 56) as usize
}

static TABLE: [Entry; 256] = {
    let mut table = [Entry { prefix: 0, suffix_and_len: 0, kind: TokenKind::Identifier }; 256];
    let mut index = 0;
    while index < KEYWORDS.len() {
        let (text, kind) = KEYWORDS[index];
        index += 1;
        let bytes = text.as_bytes();
        assert!(bytes.len() >= 2 && bytes.len() <= 11);
        let mut prefix = [0; 8];
        let mut suffix_and_len = [0; 4];
        // The length check above proves this fits in a byte.
        #[expect(clippy::cast_possible_truncation)]
        let len = bytes.len() as u8;
        suffix_and_len[3] = len;
        let mut byte_index = 0;
        while byte_index < bytes.len() {
            if byte_index < 8 {
                prefix[byte_index] = bytes[byte_index];
            } else {
                suffix_and_len[byte_index - 8] = bytes[byte_index];
            }
            byte_index += 1;
        }
        let prefix = u64::from_le_bytes(prefix);
        let suffix_and_len = u32::from_le_bytes(suffix_and_len);
        let slot = slot(prefix);
        assert!(matches!(table[slot].kind, TokenKind::Identifier), "keyword hash collision");
        table[slot] = Entry { prefix, suffix_and_len, kind };
    }
    table
};

/// The keyword spelled `text`, or [`TokenKind::Identifier`].
#[expect(clippy::inline_always)]
#[inline(always)]
pub fn match_keyword(text: &[u8]) -> TokenKind {
    let len = text.len();
    if !(2..12).contains(&len) {
        return match text {
            b"_" => TokenKind::Underscore,
            b"synchronized" => TokenKind::Synchronized,
            _ => TokenKind::Identifier,
        };
    }

    // Overlapping loads assemble the identifier without padding or reading beyond its slice.
    // The length check proves 2 <= len <= 11, so every load is in bounds and none can panic.
    let (prefix, suffix) = if len <= 4 {
        let first = u64::from(u16::from_le_bytes(*text.first_chunk().unwrap()));
        let last = u64::from(u16::from_le_bytes(*text.last_chunk().unwrap()));
        (first | (last << ((len - 2) * 8)), 0)
    } else if len <= 8 {
        let first = u64::from(u32::from_le_bytes(*text.first_chunk().unwrap()));
        let last = u64::from(u32::from_le_bytes(*text.last_chunk().unwrap()));
        (first | (last << ((len - 4) * 8)), 0)
    } else {
        let first = u64::from_le_bytes(*text.first_chunk().unwrap());
        let last = u32::from_le_bytes(*text.last_chunk().unwrap());
        (first, last >> ((12 - len) * 8))
    };
    // The length check above proves len fits in u32.
    #[expect(clippy::cast_possible_truncation)]
    let suffix_and_len = suffix | ((len as u32) << 24);
    let entry = TABLE[slot(prefix)];
    if entry.prefix == prefix && entry.suffix_and_len == suffix_and_len {
        entry.kind
    } else {
        TokenKind::Identifier
    }
}
