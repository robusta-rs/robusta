# Changelog

All notable changes to this package will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0).

## [0.5.0] - 2027-01-02

No significant changes.

## [0.4.0] - 2027-01-02

### 💥 BREAKING CHANGES

- b9ac219 linter: [**BREAKING**] Read and remove suppression comments as ESLint does: only commas separate rule names, the dashes before an explanation need whitespace on both sides, and a `robusta-disable-line` block comment has to fit on one line (#688) (robusta-barista[bot])

### 🚀 Features

- e26f7cd linter/redundant-return: Report a return that a `break` follows, and keep one before a later label (#705) (robusta-barista[bot])
- 4d533b3 parser: Report a `return` or `yield` that is not allowed where it is (#701) (robusta-barista[bot])
- 78e06f1 parser: Report a modifier that a declaration cannot have (#699) (robusta-barista[bot])
- 0d541bd cli: Apply every fix in a file in the editor (#694) (robusta-barista[bot])
- b70a397 cli: Fix or silence lint findings in the editor (#691) (robusta-barista[bot])
- a2ba169 linter: Say on each rule's page which version added it (#689) (robusta-barista[bot])
- a394117 parser: Report repeated and conflicting modifiers (#618) (robusta-barista[bot])

### ⚡ Performance

- 2a536de semantic: Store scopes and symbols in tables reserved up front (#684) (robusta-barista[bot])
- 2d085c4 linter: Build each rule's context once per file (#628) (robusta-barista[bot])
- 52af6ce linter: Find repeated imports without copying the import list (#611) (robusta-barista[bot])

### 📚 Documentation

- 99a6b66 agents: Link the linter generator to its regeneration steps (#608) (robusta-barista[bot])

## [0.3.0] - 2026-12-26

### 💥 BREAKING CHANGES

- 123db59 linter: [**BREAKING**] Read `robusta-disable-next-line` only on a line of its own (#443) (robusta-captain[bot])

### 🚀 Features

- 0d1611e cli: Give each code in the SARIF report the texts GitHub requires (#414) (ThomasRopke)
- e963675 cli: Give the SARIF report the fields oxlint's carries (#404) (ThomasRopke)
- bee21e7 cli: Color the default report in CI and link rule codes (#290) (ThomasRopke)
- d6efb95 semantic: Report redeclared fields, classes, and imports (#284) (ThomasRopke)

### 🐛 Bug Fixes

- f529c34 parser: Accept a `;` before an import or a module declaration (#584) (robusta-barista[bot])
- 4a5e402 lexer: Keep ignorable characters above U+FFFF in names (#573) (robusta-barista[bot])
- 3278137 parser: Read `yield` as a name outside a switch expression (#572) (robusta-barista[bot])
- dd341e3 parser: Accept `var` as a type name (#567) (robusta-barista[bot])
- 19bae49 parser: Accept `_` as an ordinary name (#565) (robusta-barista[bot])
- 78263d8 semantic: Keep a pattern variable that a `do` body without braces introduces (#525) (robusta-barista[bot])
- 0ea10a4 linter: Report a line suppression as unused where a later one covers the same finding (#418) (ThomasRopke)
- 3bb4116 linter: Report unboxing after a wrapper cast in broken-null-check (#381) (ThomasRopke)
- aa593bf linter: Report `x.new` and `synchronized (x)` in broken-null-check (#380) (ThomasRopke)
- 99c2860 semantic: Keep pattern variables a `finally` may hold in scope (#321) (ThomasRopke)
- 4cb7cad semantic: Keep bindings a pattern variable may only shadow (#320) (ThomasRopke)

### ⚡ Performance

- 65e6f5c linter: Parse only documentation comments that can hold an imported name (#543) (robusta-barista[bot])
- 77ed3da linter: Look for `@SuppressWarnings` only when a rule reports a finding (#537) (robusta-barista[bot])
- 7fc7c46 linter: Find repeated imports without allocating per name (#485) (robusta-captain[bot])
- cb6bbfb semantic: Stop mapping declaration nodes to their symbols (#468) (robusta-captain[bot])
- 09e897d linter: Look for a discarded read only on locals that are written (#465) (robusta-captain[bot])

### 📚 Documentation

- 84fde53 linter: Shorten the comments of `broken-null-check` and rule timing (#453) (robusta-captain[bot])

