# Changelog

All notable changes to this package will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0).

## [0.5.0] - 2027-01-02

No significant changes.

## [0.4.0] - 2027-01-02

### 🚀 Features

- 8486b2b parser: Report a body on an abstract, native or interface method (#703) (robusta-barista[bot])
- 4d533b3 parser: Report a `return` or `yield` that is not allowed where it is (#701) (robusta-barista[bot])
- 78e06f1 parser: Report a modifier that a declaration cannot have (#699) (robusta-barista[bot])

### 🐛 Bug Fixes

- 614d1e3 formatter: Keep a `<!doctype ...>` and a CDATA section in a `/** */` comment as written (#712) (robusta-barista[bot])
- 45de12e formatter: Break a method chain at the same calls when a line comment follows an argument (#711) (robusta-barista[bot])
- 7a4b26f formatter: Keep the first operand after `=` or `->` on one line when a line comment follows it (#710) (robusta-barista[bot])
- 5a72903 formatter: Wrap no inline tag of a Javadoc comment before its `}` where an `@` follows (#709) (robusta-barista[bot])
- fbaaba5 formatter: Fill a number array whose rows do not fit after a comment on its `{` line (#708) (robusta-barista[bot])
- 4343c32 formatter: Keep `.stream()` on a chain's first line when a comment follows it (#707) (robusta-barista[bot])
- 56144af formatter: Keep an unbraced body on the line of a `)` that a comment moves (#700) (robusta-barista[bot])
- fcd6936 formatter: Break a filled line before comments that end their line (#682) (robusta-barista[bot])
- f608573 formatter: Add no period after a Unicode escape that spells no letter or digit (#679) (robusta-barista[bot])
- 10974ce formatter: Settle a blank line after a short method chain receiver in one pass (#678) (robusta-barista[bot])
- b2a56c4 formatter: Indent a text block and a switch rule's body from the statement after a multi-line comment (#677) (robusta-barista[bot])
- 5ef8767 formatter: Space a comment after explicit type arguments, and leave its length out of the line width (#676) (robusta-barista[bot])
- f99bdb8 formatter: Start a line with an assert's `:` after a comment that ends the condition's line (#675) (robusta-barista[bot])
- 710f972 formatter: Place a declaration's annotations as without the line comment after its type (#672) (robusta-barista[bot])
- 134b6d3 formatter: Keep the layout around a cast or prefix operator where a comment after it breaks no line (#671) (robusta-barista[bot])
- 7560c19 formatter: Line up a chain's `})` with an operator on the next line, and keep its lambda on the line of its call (#670) (robusta-barista[bot])
- 7f2bd2d formatter: Place operators and conditionals after a chain like `a().b(...)` as after one call (#669) (robusta-barista[bot])
- 8ff3cfe formatter: Place the code after an array access's `]` as after other closing brackets (#668) (robusta-barista[bot])
- 89a4dca formatter: Break before an `&&` that does not fit after an operator on its own line (#665) (robusta-barista[bot])
- d6e59cc formatter: Fit the code after a block in call arguments to the line width (#664) (robusta-barista[bot])
- 8ee8a2f formatter: Place the code after a cast that breaks as after one that does not (#663) (robusta-barista[bot])
- 5ab59d9 formatter: Line up a call on its own line behind a cast with the code after it (#661) (robusta-barista[bot])
- 70b1358 formatter: Lay out a comment before code on its line as part of that code (#660) (robusta-barista[bot])
- 0fc2171 formatter: Indent the line after a cast in a header past the body (#659) (robusta-barista[bot])
- 3ec4ca8 formatter: Format block quote paragraphs in Markdown Javadoc (#632) (robusta-barista[bot])

### ⚡ Performance

- c03354c formatter: Respell a comment's line breaks only when one is escaped (#657) (robusta-barista[bot])
- 1d105d0 formatter: Ask each member chain segment once for a comment (#624) (robusta-barista[bot])

## [0.3.0] - 2026-12-26

### 💥 BREAKING CHANGES

- 123db59 linter: [**BREAKING**] Read `robusta-disable-next-line` only on a line of its own (#443) (robusta-captain[bot])

### 🚀 Features

- 7b7ba97 formatter: Keep a lone lambda's parameters on the call's line (#401) (ThomasRopke)
- feb9b8b formatter: Start a lone call argument on the outer call's line (#399) (ThomasRopke)
- 21b7c8b formatter: Open a call with wide arguments beside its operator (#398) (ThomasRopke)
- 05a588c formatter_core: Add a hard line that leaves its groups free to fit (#369) (ThomasRopke)
- b9f02b0 formatter: Keep the rows argument lists are written in (#293) (ThomasRopke)
- ba4c1a1 formatter: Keep the rows array initializers are written in (#289) (ThomasRopke)

### 🐛 Bug Fixes

- 41c7303 formatter: Keep block tags in order where one could close an HTML tag (#595) (robusta-barista[bot])
- e41dedf formatter: Read an `@` after an HTML tag on two lines as javadoc does (#594) (robusta-barista[bot])
- 703000f formatter: Read a malformed block HTML tag of a Javadoc comment as text (#593) (robusta-barista[bot])
- 445b214 formatter: Read HTML and type arguments after a Javadoc tag as javadoc does (#592) (robusta-barista[bot])
- af9d9f9 formatter: Keep a Javadoc comment with Unicode-escaped markup as written (#591) (robusta-barista[bot])
- bfcc2bb formatter: Read no HTML in an attribute value of a Javadoc comment (#590) (robusta-barista[bot])
- 8e9fa93 formatter: Keep block HTML beside the `@deprecated` it touches (#589) (robusta-barista[bot])
- 3f2c19a formatter: Add no period or capital inside an inline tag (#588) (robusta-barista[bot])
- 8f6eea9 formatter: Keep an `@deprecated` line after a block HTML tag (#587) (robusta-barista[bot])
- 8609879 formatter: Put no summary period inside an HTML comment (#586) (robusta-barista[bot])
- 0b41ee8 formatter: Wrap a `{@code}` tag on several lines like the text around it (#585) (robusta-barista[bot])
- f529c34 parser: Accept a `;` before an import or a module declaration (#584) (robusta-barista[bot])
- 42087bb formatter: Keep the HTML comments of a `/** */` comment as written (#583) (robusta-barista[bot])
- eb3cea0 formatter: Read the tags of a `/** */` comment as javadoc does (#582) (robusta-barista[bot])
- 3c41043 parser: Accept a keyword that holds an ignorable character (#566) (robusta-barista[bot])
- 19bae49 parser: Accept `_` as an ordinary name (#565) (robusta-barista[bot])
- 7735eda formatter: Read the description of a tag in a `///` comment as Markdown of its own (#561) (robusta-barista[bot])
- 004f314 formatter: Find the tags of a `///` comment before its Markdown, as javadoc does (#559) (robusta-barista[bot])
- 3677818 formatter: Keep an escaped `@@` or `@*` line in its Javadoc paragraph (#558) (robusta-barista[bot])
- a636d0f formatter: Keep the text of an inline tag out of the Markdown around it (#557) (robusta-barista[bot])
- 4d34102 formatter: Read a line that starts with `@` inside an inline tag as the text of that tag (#555) (robusta-barista[bot])
- d12f39c formatter: Keep the text of an inline tag in a `<table>` or `<pre>` of a Markdown comment (#552) (robusta-barista[bot])
- 9f008c9 formatter: Indent `outer.new`, `Outer.this` and `String.class` after a comment as a field access (#548) (robusta-barista[bot])
- 1b48feb formatter: Let type clauses share a line after a line comment (#549) (robusta-barista[bot])
- c5f641c formatter: Keep the lines of an argument row when a comment follows it (#550) (robusta-barista[bot])
- 54f8e9b formatter: Keep a comment after the comma before a grouped last argument (#523) (robusta-barista[bot])
- 9c23eb1 formatter: Keep text after a blank line in a Markdown comment's inline tag or `<pre>` (#522) (robusta-barista[bot])
- df5b4b1 formatter: Keep a comment before the `(` of a `for` without an initializer (#471) (robusta-captain[bot])
- 40a5afe formatter: Print a text block with an escaped line break as written (#462) (robusta-captain[bot])
- b0f24e8 formatter: Line up the closing brackets of an assignment in parentheses (#442) (robusta-captain[bot])
- 5e62658 javadoc: Read Markdown comments as the `javadoc` tool does (#434) (ThomasRopke)
- 788cfc1 formatter: Line up closing brackets in parentheses, and stop a panic on a cast text block (#433) (ThomasRopke)
- 01f132f formatter: Keep code on the closing line of an enhanced `for` header or an array creation (#432) (ThomasRopke)
- d9b32ea formatter: Keep `})` together after a block comment between lambdas (#431) (ThomasRopke)
- a93824c formatter: Place a lambda under a cast or in parentheses as one without (#430) (ThomasRopke)
- 1085cfa formatter: Keep blank lines and literals after `<p>@word` as written (#428) (ThomasRopke)
- e45c122 formatter: Insert no `<p>` before any block HTML element (#427) (ThomasRopke)
- c4bfaab formatter: Open a call beside its operator after an indented comment line (#426) (ThomasRopke)
- 92b0352 formatter: Keep a fitting type whole before a line comment and its name (#425) (ThomasRopke)
- b1c3c3d formatter: Line up a chain's closing brackets with a nested operator (#424) (ThomasRopke)
- 8e23c31 formatter: Keep a short conditional after a call on an array element (#423) (ThomasRopke)
- 5a8e555 formatter: Keep a call flat before an operator on its own line (#422) (ThomasRopke)
- d719a7b formatter: Measure an operator after brackets before code on its own line (#421) (ThomasRopke)
- a4ddfd0 formatter: Keep a two-call chain's closing brackets in place before an operator (#411) (ThomasRopke)
- 6398d39 formatter: Keep a call after a cast's closing brackets on their line (#410) (ThomasRopke)
- 282c429 formatter: Group parenthesized arguments as without the parentheses (#408) (ThomasRopke)
- b82b0ee formatter: Choose a list's layout without the code after it (#406) (ThomasRopke)
- 9409877 formatter: Fit code after a chain's last call, also behind casts (#397) (ThomasRopke)
- 4eb66b6 formatter: Measure an operator after moved-in closing brackets (#395) (ThomasRopke)
- 015a53d formatter: Keep a one-call chain's call flat after its head breaks (#394) (ThomasRopke)
- 34c8f59 formatter: Follow chain brackets in last calls and behind casts (#393) (ThomasRopke)
- f0aa14b formatter: Keep an operator after a chain's closing brackets only where it fits (#392) (ThomasRopke)
- a6c11db formatter: Indent code that a comment moves below `return` (#391) (ThomasRopke)
- 18f305b formatter: Keep a line comment after a switch rule's `->` there (#390) (ThomasRopke)
- dcec963 formatter: Measure a short name against a `for` header's indent (#389) (ThomasRopke)
- 25f77c7 formatter: Stack a method annotation before a type-parameter break (#388) (ThomasRopke)
- 55dd342 formatter: Stack annotations before a declarator list's name moves (#384) (ThomasRopke)
- 7b2e106 formatter_core: Print an alignment before an indent as a tab (#378) (ThomasRopke)
- da8719b formatter: Keep list rows of any item kind and length (#368) (ThomasRopke)
- d26c42c formatter: Space Markdown code blocks and keep blanks before tags (#356) (ThomasRopke)
- 27ca347 formatter: Keep Javadoc with escaped line terminators as written (#334) (ThomasRopke)
- 8129a6d formatter: Keep block comment line breaks spelled beside an escape (#333) (ThomasRopke)
- e3453a7 formatter: Keep `\r` line endings apart from an escaped line feed (#332) (ThomasRopke)
- f1a3147 formatter: Place text blocks whose line breaks are Unicode escapes (#331) (ThomasRopke)
- 9d8811d formatter: Keep a conditional after a two-call chain's brackets (#330) (ThomasRopke)
- 75b9b38 formatter: Keep a conditional after a comparison's closing brackets (#329) (ThomasRopke)
- 7cff735 formatter: Keep a short name's first call after `=` or `:` comments (#328) (ThomasRopke)
- 75f6029 formatter: Indent case label lines twice, wrap annotated patterns (#326) (ThomasRopke)
- b2d2860 formatter: Keep a row's lambda grouped when a comment leads it (#325) (ThomasRopke)
- bd87297 formatter: Break a one-call chain before its call where it overflows (#323) (ThomasRopke)
- a32e068 formatter: Keep a short name's first call after a `for` colon (#319) (ThomasRopke)
- 18de690 formatter: Group annotations in type parameters (#312) (ThomasRopke)
- f630378 formatter: Group annotations in try, for, catch, and record patterns (#311) (ThomasRopke)
- 665df4f formatter: Indent nested operators one level past the outer ones (#308) (ThomasRopke)
- 34e6420 formatter: Place declaration annotations as one group (#307) (ThomasRopke)
- fc5c7f0 formatter: Lay out text blocks spelled with Unicode escapes (#305) (ThomasRopke)
- 1816723 formatter: Start a long annotation value on the line after `=` (#297) (ThomasRopke)
- 19baeb8 formatter: Place code after a closing """ as after closing brackets (#294) (ThomasRopke)
- 9a6267d formatter: Follow the closing brackets behind a cast (#283) (ThomasRopke)
- bab85e8 formatter: Follow the closing brackets that end a method chain (#282) (ThomasRopke)
- c89fe85 formatter: Place operators, conditionals and bodies after brackets (#281) (ThomasRopke)
- 953218b formatter: Keep a declared name after any short type (#280) (ThomasRopke)
- 3c459bd formatter: Keep a short name's first call only on its own line (#278) (ThomasRopke)

### ⚡ Performance

- 69e2372 formatter: Leave out the indent after a break where no line can use it (#540) (robusta-barista[bot])
- 4d1b709 formatter: Look for an assignment's operator only when a comment comes before its right side (#474) (robusta-captain[bot])
- 28085a0 formatter: Format calls nested in lambdas without exponential time (#409) (ThomasRopke)
- 939a541 formatter: Normalize carriage returns straight into the arena (#318) (ThomasRopke)

### 📚 Documentation

- 50e326d formatter: Add a crate guide and point the root test table to it (#361) (ThomasRopke)

