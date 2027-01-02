# Changelog

All notable changes to this package will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0).

## [0.5.0] - 2027-01-02

No significant changes.

## [0.4.0] - 2027-01-02

### 🐛 Bug Fixes

- 45de12e formatter: Break a method chain at the same calls when a line comment follows an argument (#711) (robusta-barista[bot])
- 7a4b26f formatter: Keep the first operand after `=` or `->` on one line when a line comment follows it (#710) (robusta-barista[bot])
- b2a56c4 formatter: Indent a text block and a switch rule's body from the statement after a multi-line comment (#677) (robusta-barista[bot])
- 710f972 formatter: Place a declaration's annotations as without the line comment after its type (#672) (robusta-barista[bot])
- d6e59cc formatter: Fit the code after a block in call arguments to the line width (#664) (robusta-barista[bot])
- 3ec4ca8 formatter: Format block quote paragraphs in Markdown Javadoc (#632) (robusta-barista[bot])

### ⚡ Performance

- 8247591 parser: Collect short lists in one arena allocation (#623) (robusta-barista[bot])

## [0.3.0] - 2026-12-26

### 🚀 Features

- 7b7ba97 formatter: Keep a lone lambda's parameters on the call's line (#401) (ThomasRopke)
- 21b7c8b formatter: Open a call with wide arguments beside its operator (#398) (ThomasRopke)
- 05a588c formatter_core: Add a hard line that leaves its groups free to fit (#369) (ThomasRopke)

### 🐛 Bug Fixes

- 40a5afe formatter: Print a text block with an escaped line break as written (#462) (robusta-captain[bot])
- c4bfaab formatter: Open a call beside its operator after an indented comment line (#426) (ThomasRopke)
- 5a8e555 formatter: Keep a call flat before an operator on its own line (#422) (ThomasRopke)
- 25f77c7 formatter: Stack a method annotation before a type-parameter break (#388) (ThomasRopke)
- 7b2e106 formatter_core: Print an alignment before an indent as a tab (#378) (ThomasRopke)
- f1a3147 formatter: Place text blocks whose line breaks are Unicode escapes (#331) (ThomasRopke)
- 953218b formatter: Keep a declared name after any short type (#280) (ThomasRopke)

### ⚡ Performance

- 69e2372 formatter: Leave out the indent after a break where no line can use it (#540) (robusta-barista[bot])
- 28085a0 formatter: Format calls nested in lambdas without exponential time (#409) (ThomasRopke)
- 684a09a formatter_core: Print a flat group in one loop and decide indent_if_group_breaks once (#360) (ThomasRopke)
- 26e92cc formatter_core: Decide group expansion in the printer and skip flat groups in fits (#359) (ThomasRopke)
- 939a541 formatter: Normalize carriage returns straight into the arena (#318) (ThomasRopke)

### 📚 Documentation

- 4182ce3 formatter: Add an AGENTS.md for the formatter core (#292) (ThomasRopke)

