# Robusta Parser

Java parser for finalized syntax through Java 27, producing a typed AST with source spans.

## Overview

This crate provides a parser for Java that produces a complete Abstract Syntax Tree (AST). It supports finalized Java syntax through Java 27.

## Key Features

- **Complete language support**: Finalized Java syntax through Java 27
- **Compilation units**: Ordinary, compact, and modular forms
- **Error recovery**: Recovers from some syntax errors; fatal errors return an empty compilation unit
- **Comprehensive AST**: Typed nodes with byte-accurate source positions

## Architecture

### Parser Design

- **Recursive descent**: Hand-written recursive descent parser architecture
- **Error recovery**: Recovers at declaration, member, statement, and selected-list boundaries, and reports a `Clean`, `Recovered`, or `Fatal` outcome
- **Memory efficient**: Allocates the AST in an arena
- **Source input**: Tokenizes a complete UTF-8 source string, then parses with token lookahead where needed

### Language Support

- **Declarations**: Classes, interfaces, enums, records, and annotation interfaces
- **Modules**: Module declarations and module import declarations
- **Patterns**: Type and record patterns in `instanceof` and `switch`
- **Contextual keywords**: Words such as `var`, `record`, and `yield` are resolved by position and stay usable as identifiers elsewhere

### AST Structure

The parser produces an AST that closely follows the Java Language Specification:

- **Accurate positions**: Every node has a span, a half-open byte range into the source text
- **Comments and source text**: The compilation unit keeps the original source text and its comments in source order, so spans recover any node's text and the comments and whitespace in and around it
- **Type-safe**: Leverages Rust's type system for correctness
- **Visitor-friendly**: Designed for read-only traversal and analysis

The parser is the foundation for Robusta's formatter and linter, providing the AST they format and analyze.
