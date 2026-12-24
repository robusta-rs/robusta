# Changelog

All notable changes to this package will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0).

## [0.3.0] - 2026-12-24

### 💥 BREAKING CHANGES

- 123db59 linter: [**BREAKING**] Read `robusta-disable-next-line` only on a line of its own, and remove range comments (#443) (robusta-captain[bot])

### 🚀 Features

- 7b7ba97 formatter: Keep a lone lambda's parameters on the call's line (#401) (ThomasRopke)
- feb9b8b formatter: Start a lone call argument on the outer call's line (#399) (ThomasRopke)
- 21b7c8b formatter: Open a call with wide arguments beside its operator (#398) (ThomasRopke)
- 05a588c formatter_core: Add a hard line that leaves its groups free to fit (#369) (ThomasRopke)
- b9f02b0 formatter: Keep the rows argument lists are written in (#293) (ThomasRopke)
- ba4c1a1 formatter: Keep the rows array initializers are written in (#289) (ThomasRopke)
- 6e83e47 linter: Add `robusta-disable` and `robusta-enable` range comments (#287) (ThomasRopke)

### 🐛 Bug Fixes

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
- 8fbbe32 formatter: Keep the line after an import's next-line suppression (#407) (ThomasRopke)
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
- 97a844e formatter: Keep lint range comment lines in place (#288) (ThomasRopke)
- 9a6267d formatter: Follow the closing brackets behind a cast (#283) (ThomasRopke)
- bab85e8 formatter: Follow the closing brackets that end a method chain (#282) (ThomasRopke)
- c89fe85 formatter: Place operators, conditionals and bodies after brackets (#281) (ThomasRopke)
- 953218b formatter: Keep a declared name after any short type (#280) (ThomasRopke)
- 3c459bd formatter: Keep a short name's first call only on its own line (#278) (ThomasRopke)

### ⚡ Performance

- 4d1b709 formatter: Look for an assignment's operator only when a comment comes before its right side (#474) (robusta-captain[bot])
- 28085a0 formatter: Format calls nested in lambdas without exponential time (#409) (ThomasRopke)
- 939a541 formatter: Normalize carriage returns straight into the arena (#318) (ThomasRopke)

### 📚 Documentation

- 50e326d formatter: Add a crate guide and point the root test table to it (#361) (ThomasRopke)

