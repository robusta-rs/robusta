pub mod body;

use crate::ast_nodes::AstNode;
use crate::formatter::prelude::*;
use crate::formatter::separated::argument_list_end;
use crate::formatter::trivia::format_documentation_comments_before;
use crate::print::FormatWrite;
use crate::print::annotations::{
    format_modifiers_inline, format_modifiers_stacked, modifiers_wrap_line,
    stacked_modifiers_wrap_line,
};
use crate::print::call_like_expression::arguments::format_arguments;
use crate::print::parameters::{
    comments_follow_paren, format_record_header, line_comment_past_parameters,
};
use crate::print::type_parameters::format_type_declaration_parameters;
use crate::utils::braced_body::{Body, format_head_body};
use crate::utils::format_node_without_trailing_comments::format_content_without_comments_after;
use crate::utils::statement_body::{
    format_on_wrapped_line, format_on_wrapped_line_with_indent, write_comments_before_opener,
    write_comments_between_blocks, write_same_line_comments_before_opener,
};
use robusta_allocator::Vec;
use robusta_ast::{
    AnnotationInterfaceDeclaration, BindingIdentifier, ClassDeclaration, Comment, ElementValue,
    EnumConstant, EnumDeclaration, InitializerBlock, InterfaceDeclaration, Modifier,
    RecordDeclaration, RecordHeader, Type, TypeName, TypeParameters,
};
use robusta_formatter_core::{FormatElements, GroupId, format_args, write};
use robusta_span::GetSpan;
use std::cell::Cell;

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, ClassDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let clauses = [
            FormatDeclarationClause::superclass(self.superclass()),
            FormatDeclarationClause::types("implements", self.interfaces()),
            FormatDeclarationClause::names("permits", self.permits()),
        ];
        FormatTypeHead::new("class", self.modifiers(), self.name(), self.type_params(), &node.body)
            .format_header(f, &clauses);
        format_head_body(&self.body(), f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, InterfaceDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let clauses = [
            FormatDeclarationClause::types("extends", self.extends()),
            FormatDeclarationClause::names("permits", self.permits()),
        ];
        let head = FormatTypeHead::new(
            "interface",
            self.modifiers(),
            self.name(),
            self.type_params(),
            &node.body,
        );
        head.format_header(f, &clauses);
        format_head_body(&self.body(), f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, RecordDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let clauses = [FormatDeclarationClause::types("implements", self.interfaces())];
        let head = FormatTypeHead {
            record_header: Some(self.header()),
            ..FormatTypeHead::new(
                "record",
                self.modifiers(),
                self.name(),
                self.type_params(),
                &node.body,
            )
        };
        head.format_header(f, &clauses);
        // A line comment that rides past an empty `()` moves behind the `{`, so
        // the comments before the `{` move with it, and then behind the `}` of an
        // empty body, as after a method's `()`.
        if let Some(comment) = head.comment_past_empty_record_header(f, node) {
            let brace_end = f.comments().position_after_character(node.body.span.start, b'{');
            f.context_mut()
                .comments_mut()
                .mark_line_comment_moved_behind(brace_end, brace_end, &comment);
        }
        format_head_body(&self.body(), f);
        if node.body.members.is_empty()
            && let Some(comment) = head.comment_past_empty_record_header(f, node)
        {
            let end = node.span.end;
            f.context_mut().comments_mut().mark_line_comment_moved_behind(end, end, &comment);
        }
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, AnnotationInterfaceDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let head =
            FormatTypeHead::new("@interface", self.modifiers(), self.name(), None, &node.body);
        head.format_after_modifiers(f, &format_with(|f| head.format_name(f, None)));
        format_head_body(&self.body(), f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, EnumDeclaration<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        let clauses = [FormatDeclarationClause::types("implements", self.interfaces())];
        FormatTypeHead::new("enum", self.modifiers(), self.name(), None, &node.body)
            .format_header(f, &clauses);
        format_head_body(&self.body(), f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, EnumConstant<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        let node = self.inner();
        format_modifiers_inline(f, &self.modifiers());
        let rest = format_with(|f| {
            format_content_without_comments_after(&self.name(), node.name.span.end, f);
            if let Some(arguments) = self.args() {
                write_comments_before_opener(node.name.span.end, b'(', f);
                let close_end = argument_list_end(f, &arguments, node.name.span.end);
                format_arguments(f, &arguments, close_end);
            }
            if let Some(body) = self.body() {
                format_head_body(&body, f);
            }
        });
        format_on_wrapped_line(modifiers_wrap_line(f, &node.modifiers), &rest, f);
    }
}

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, InitializerBlock<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        if self.is_static {
            "static".fmt(f);
            format_head_body(&self.block(), f);
        } else {
            self.block().fmt(f);
        }
    }
}

struct FormatTypeHead<'parent, 'ast, B> {
    keyword: &'static str,
    modifiers: AstNode<'parent, 'ast, Vec<'ast, Modifier<'ast>>>,
    name: AstNode<'parent, 'ast, BindingIdentifier<'ast>>,
    type_params: Option<AstNode<'parent, 'ast, TypeParameters<'ast>>>,
    /// A record's header, between its name or type parameters and its clauses.
    record_header: Option<AstNode<'parent, 'ast, RecordHeader<'ast>>>,
    body: &'parent B,
}

impl<'parent, 'ast, B: Body> FormatTypeHead<'parent, 'ast, B> {
    fn new(
        keyword: &'static str,
        modifiers: AstNode<'parent, 'ast, Vec<'ast, Modifier<'ast>>>,
        name: AstNode<'parent, 'ast, BindingIdentifier<'ast>>,
        type_params: Option<AstNode<'parent, 'ast, TypeParameters<'ast>>>,
        body: &'parent B,
    ) -> Self {
        Self { keyword, modifiers, name, type_params, record_header: None, body }
    }

    /// The modifiers, then `rest`, the header from the keyword, which continues
    /// the line a comment before the `(` of an annotation among them wraps.
    fn format_after_modifiers(
        &self,
        f: &mut JavaFormatter<'_, 'ast>,
        rest: &impl Format<'ast, JavaFormatContext<'ast>>,
    ) {
        format_modifiers_stacked(f, &self.modifiers);
        format_on_wrapped_line(stacked_modifiers_wrap_line(f, &self.modifiers), rest, f);
    }

    fn format_name(&self, f: &mut JavaFormatter<'_, 'ast>, first_clause_start: Option<u32>) {
        write!(f, [self.keyword, space()]);
        let name_end = self.name.span.end;
        if self.type_params.is_some() {
            format_content_without_comments_after(&self.name, name_end, f);
            write_same_line_comments_before_opener(name_end, b'<', f);
        } else {
            let trailing_end = first_clause_start.unwrap_or(name_end);
            format_content_without_comments_after(&self.name, trailing_end, f);
        }
    }

    fn format_header(
        &self,
        f: &mut JavaFormatter<'_, 'ast>,
        clauses: &[FormatDeclarationClause<'_, 'ast>],
    ) {
        let (record_header, body) = (&self.record_header, self.body);
        let empty_body = body.is_empty();
        let body_starts_with_declaration = body.starts_with_declaration();
        let name_end = self.name.span.end;
        let params_end = self.end();
        let head_end = record_header.as_ref().map_or(params_end, |header| header.span.end);
        let has_clauses = clauses.iter().any(|clause| clause.entries.last_end().is_some());
        // Comments after the keyword lead its first entry, even on the head's line.
        let first_clause_start = (has_clauses && record_header.is_none())
            .then(|| f.comments().token_start_after(head_end));
        let before_params = self
            .type_params
            .as_ref()
            .map_or(&[][..], |params| f.comments().comments_in_range(name_end, params.span.start));
        // An empty body could leave the comment before the next member.
        let keep_javadoc = record_header.is_some() || empty_body && !has_clauses;
        let documentation_before_params =
            keep_javadoc && before_params.iter().any(Comment::is_documentation);
        let after_params = first_clause_start
            .map_or(&[][..], |start| f.comments().comments_in_range(head_end, start));
        let name_line = same_line_comments(before_params);
        let name_has_suffix = name_line.iter().any(Comment::is_line);
        let params_have_suffix = same_line_comments(after_params).iter().any(Comment::is_line);
        // Without a clause, a line comment after the name rides past the `{`, unless a
        // documentation comment on the name's line would come to document the body's
        // first declaration.
        let documentation_rides = name_line.iter().any(Comment::is_documentation);
        let grouped = (has_clauses
            || record_header.is_none() && documentation_rides && body_starts_with_declaration)
            && (name_has_suffix || params_have_suffix);
        let heritage = grouped.then(|| f.state().group_id("heritage"));
        // Keep a block with the name's line comment. Without a clause, keep
        // that line comment before `<` if a later line comment breaks the
        // type parameters or would join the name's comment past the header.
        let params_start_line = name_has_suffix
            && (documentation_before_params
                || before_params.first().is_some_and(Comment::is_block)
                || !has_clauses
                    && name_line.last().is_some_and(|comment| {
                        comment.is_line()
                            && !comment.is_documentation()
                            && self.type_params.as_ref().is_some_and(|params| {
                                f.comments()
                                    .all_comments_in_range(comment.span.end, params.span.end)
                                    .any(Comment::is_line)
                                    || self.line_comment_follows(comment, f)
                            })
                    }));
        // After a `///` comment that ends the name's line, or a line comment
        // that keeps the `<` on the next line, the `<` is indented twice, as a
        // moved method name is.
        let indent_head = params_start_line || documentation_comment_ends_line(before_params);
        let params_continuation = (record_header.is_some() && name_has_suffix && !indent_head)
            .then(|| f.state().group_id("type_parameters_continuation"));
        let name_through_clauses = format_once(|f| {
            self.format_name(f, first_clause_start);
            format_type_clauses(f, head_end, clauses, heritage, |f| {
                let mut components = None;
                let head = format_once(|f| {
                    if keep_javadoc && let Some(params) = &self.type_params {
                        format_documentation_comments_before(name_end, params.span.start, f);
                    }
                    if let Some(params) = &self.type_params {
                        let parameters = format_once(|f| {
                            format_type_declaration_parameters(f, params, has_clauses);
                        });
                        if params_start_line {
                            write!(f, [line_suffix_boundary(), parameters]);
                        } else if name_has_suffix {
                            let continuation = format_once(|f| {
                                format_on_wrapped_line_with_indent(
                                    !indent_head,
                                    true,
                                    &format_args!(soft_line_break(), parameters),
                                    f,
                                );
                            });
                            group(&continuation).with_group_id(params_continuation).fmt(f);
                        } else {
                            parameters.fmt(f);
                        }
                        if let Some(start) = first_clause_start
                            && params_have_suffix
                        {
                            let trailing = format_with(|f| params.format_trailing_comments(f));
                            format_content_without_comments_after(&trailing, start, f);
                        }
                    }
                    if let Some(header) = record_header {
                        let header = format_once(|f| {
                            self.format_comments_before_record_header(f, header);
                            components = format_record_header(f, header);
                        });
                        // The component list continues the indented header but
                        // can break without moving the type parameters.
                        if let Some(id) = params_continuation {
                            indent_if_group_breaks(&indent_if_group_breaks(&header, id), id).fmt(f);
                        } else {
                            header.fmt(f);
                        }
                    }
                });
                format_on_wrapped_line_with_indent(indent_head, true, &head, f);
                components
            });
        });
        let header = format_once(|f| self.format_after_modifiers(f, &name_through_clauses));
        if let Some(heritage) = heritage {
            group(&header).with_group_id(Some(heritage)).fmt(f);
            // Without a clause, the header is grouped only to keep a documentation
            // comment before the `{`, which then starts the next line.
            if !has_clauses {
                if_group_breaks(&hard_line_break()).with_group_id(Some(heritage)).fmt(f);
            }
        } else {
            header.fmt(f);
        }
    }

    /// The comments between a record's name, or its type parameters, and the
    /// `(` of its header, unless they move after the `(`, as before a method's
    /// `(`. A line comment that ends their line otherwise rides past the
    /// header.
    fn format_comments_before_record_header(
        &self,
        f: &mut JavaFormatter<'_, 'ast>,
        header: &AstNode<'_, 'ast, RecordHeader<'ast>>,
    ) {
        let start = self.end();
        let paren = header.span.start;
        if self.comments_follow_paren(header, f) {
            return;
        }
        match &self.type_params {
            Some(params) => params.format_trailing_comments(f),
            None => self.name.format_trailing_comments(f),
        }
        format_documentation_comments_before(start, paren, f);
        write_comments_between_blocks(f.comments().comments_before(paren), f);
    }

    /// The line comment printed last, ending the line of a record's name or of
    /// its type parameters, when it rides past the empty `()` of `record`, with
    /// no clause after them.
    fn comment_past_empty_record_header(
        &self,
        f: &JavaFormatter<'_, '_>,
        record: &RecordDeclaration<'_>,
    ) -> Option<Comment> {
        let (start, paren) = (self.end(), record.header.span.start);
        if !record.header.components.is_empty()
            || !record.interfaces.is_empty()
            || self.comments_follow_paren(&record.header, f)
        {
            return None;
        }
        line_comment_past_parameters(start, paren, f)
    }

    /// Whether the rest of the header's line after the line comment `comment`
    /// holds a `//` comment, which would come behind it there, as
    /// `Comments::line_comment_after_on_line` finds it, with the line ending
    /// after the `{` of a body with members or comments, or else at the body's
    /// end. A comment the header moves to a later line does not count. In a
    /// record header, the comments after its `(`, and those that move there
    /// from before it, break the components onto later lines, except a line
    /// comment that comes first, which keeps the `(`'s line. A `///` comment
    /// before the `{` that a blank line ends moves after the `{` onto a line
    /// of its own, unless it documents the body's first declaration from
    /// before the `{`.
    fn line_comment_follows(&self, comment: &Comment, f: &JavaFormatter<'_, '_>) -> bool {
        let comments = f.comments();
        let body = self.body;
        let body_span = body.span();
        let breaks = !body.is_empty()
            || comments.all_comments_in_range(body_span.start, body_span.end).next().is_some();
        let brace_end = breaks.then(|| comments.position_after_character(body_span.start, b'{'));
        let Some(next) = comments.line_comment_after_on_line(comment, brace_end, body_span.end)
        else {
            return false;
        };
        if let Some(header) = &self.record_header
            && next.span.start < header.span.end
        {
            let paren = header.span.start;
            let from = if next.span.start > paren {
                paren
            } else if self.comments_follow_paren(header, f) {
                self.end()
            } else {
                return true;
            };
            return comments.all_comments_in_range(from, next.span.start).next().is_none()
                && header
                    .components
                    .first()
                    .is_none_or(|component| next.span.end <= component.span.start);
        }
        body.starts_with_declaration()
            || comments.token_start_after(next.span.end) != body_span.start
            || comments.line_comment_stays_after_brace(next)
    }

    /// [`comments_follow_paren`] for the comments on the line of a record's
    /// name, or of its type parameters.
    fn comments_follow_paren(&self, header: &RecordHeader<'_>, f: &JavaFormatter<'_, '_>) -> bool {
        comments_follow_paren(self.end(), header.span.start, f, |last| {
            self.line_comment_follows(last, f)
        })
    }

    /// The end of the name, or of the type parameters after it.
    fn end(&self) -> u32 {
        self.type_params.as_ref().map_or(self.name.span.end, |params| params.span.end)
    }
}

/// The first of `comments` that stay on the line of the code before them.
fn same_line_comments(comments: &[Comment]) -> &[Comment] {
    &comments[..comments.iter().take_while(|comment| !comment.preceded_by_newline()).count()]
}

/// Whether a `///` comment ends the first line of `comments`, the comments
/// after a declaration's name. At the end of that line it would document the
/// declaration that follows, so the comments cannot trail the code before them
/// as `//` comments do.
fn documentation_comment_ends_line(comments: &[Comment]) -> bool {
    same_line_comments(comments)
        .last()
        .is_some_and(|comment| comment.is_line() && comment.is_documentation())
}

#[derive(Clone, Copy)]
enum FormatDeclarationEntries<'parent, 'ast> {
    Types(AstNode<'parent, 'ast, Vec<'ast, Type<'ast>>>),
    Superclass(Option<AstNode<'parent, 'ast, Type<'ast>>>),
    Names(AstNode<'parent, 'ast, Vec<'ast, TypeName<'ast>>>),
    Value(Option<AstNode<'parent, 'ast, ElementValue<'ast>>>),
}

impl FormatDeclarationEntries<'_, '_> {
    fn len(self) -> usize {
        match self {
            Self::Types(entries) => entries.len(),
            Self::Superclass(entry) => usize::from(entry.is_some()),
            Self::Names(entries) => entries.len(),
            Self::Value(entry) => usize::from(entry.is_some()),
        }
    }

    /// Where the last named type ends, which starts the gap after its clause.
    fn last_end(self) -> Option<u32> {
        match self {
            Self::Types(entries) => entries.last().map(|entry| entry.span().end),
            Self::Superclass(entry) => entry.map(|entry| entry.span().end),
            Self::Names(entries) => entries.last().map(|entry| entry.span().end),
            Self::Value(entry) => entry.map(|entry| entry.span().end),
        }
    }

    fn has_text_block(self) -> bool {
        fn is_text_block(value: &ElementValue<'_>) -> bool {
            matches!(value, ElementValue::StringLiteral(literal) if literal.is_text_block())
        }

        let Self::Value(Some(value)) = self else { return false };
        is_text_block(&value)
            || value.as_array().is_some_and(|array| array.values.iter().any(is_text_block))
    }
}

#[derive(Clone, Copy)]
pub struct FormatDeclarationClause<'parent, 'ast> {
    keyword: &'static str,
    entries: FormatDeclarationEntries<'parent, 'ast>,
}

impl<'parent, 'ast> FormatDeclarationClause<'parent, 'ast> {
    pub const fn types(
        keyword: &'static str,
        entries: AstNode<'parent, 'ast, Vec<'ast, Type<'ast>>>,
    ) -> Self {
        Self { keyword, entries: FormatDeclarationEntries::Types(entries) }
    }

    const fn superclass(entry: Option<AstNode<'parent, 'ast, Type<'ast>>>) -> Self {
        Self { keyword: "extends", entries: FormatDeclarationEntries::Superclass(entry) }
    }

    const fn names(
        keyword: &'static str,
        entries: AstNode<'parent, 'ast, Vec<'ast, TypeName<'ast>>>,
    ) -> Self {
        Self { keyword, entries: FormatDeclarationEntries::Names(entries) }
    }

    /// An annotation interface element's `default` value, laid out as a
    /// `throws` clause.
    pub const fn default_value(entry: Option<AstNode<'parent, 'ast, ElementValue<'ast>>>) -> Self {
        Self { keyword: "default", entries: FormatDeclarationEntries::Value(entry) }
    }
}

/// Format the `(…)` list after a method, constructor, or annotation element's
/// name, then its clause.
///
/// `head_end` is where what `format_head` prints ends. The clause's comment
/// gap starts there, so a comment on the `)` line trails it however many lines
/// the list spans. `format_head` returns the list's group.
///
/// Returns where the header ends, past its clause.
pub fn format_declaration_header<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    head_end: u32,
    clause: FormatDeclarationClause<'_, 'ast>,
    format_head: impl FnOnce(&mut JavaFormatter<'_, 'ast>) -> Option<GroupId>,
) -> u32 {
    let clause_end = clause.entries.last_end();
    if let Some(clause_end) = clause_end {
        let content = format_once(|f| format_declaration_clause(f, head_end, clause, format_head));
        write!(f, [group(&content)]);
        clause_end
    } else {
        format_head(f);
        head_end
    }
}

/// Format what follows a type declaration's name: `format_head`'s type
/// parameters or record components, then the `extends`, `implements` and
/// `permits` clauses, filled as google-java-format fills them. A clause stays on
/// the line when it fits and starts a new one otherwise, as it does after what
/// split.
///
/// `head_end` is where what `format_head` prints ends, or the declared name
/// when it prints nothing. `format_head` returns the group a record's header
/// breaks in.
fn format_type_clauses<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    head_end: u32,
    clauses: &[FormatDeclarationClause<'_, 'ast>],
    heritage: Option<GroupId>,
    format_head: impl FnOnce(&mut JavaFormatter<'_, 'ast>) -> Option<GroupId>,
) {
    let mut components = None;
    let mut previous_end = head_end;
    let mut filler = f.fill();
    filler.entry(&soft_line_break_or_space(), &format_once(|f| components = format_head(f)));
    for clause in clauses.iter().copied() {
        let Some(end) = clause.entries.last_end() else { continue };
        let owes_separator = Cell::new(true);
        let separator = format_with(|f| {
            owes_separator.set(format_clause_comments(f, previous_end));
            if owes_separator.get() {
                let line = format_with(|f| {
                    if let Some(heritage) = heritage {
                        write!(
                            f,
                            [
                                if_group_breaks(&hard_line_break()).with_group_id(Some(heritage)),
                                if_group_fits_on_line(&soft_line_break_or_space())
                                    .with_group_id(Some(heritage))
                            ]
                        );
                    } else {
                        soft_line_break_or_space().fmt(f);
                    }
                });
                let line = wrapped_indent(true, &line);
                // After split components the clause writes its own separator.
                match components {
                    Some(group) => {
                        if_group_fits_on_line(&line).with_group_id(Some(group)).fmt(f);
                    }
                    None => line.fmt(f),
                }
            }
        });
        let entry =
            format_with(|f| format_type_clause(f, components, owes_separator.get(), clause));
        filler.entry(&separator, &entry);
        previous_end = end;
    }
    filler.finish();
}

/// One clause of a type declaration. After split `components`, the clause stays
/// on the `)` line, as a `throws` clause does.
fn format_type_clause<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    components: Option<GroupId>,
    owes_separator: bool,
    clause: FormatDeclarationClause<'_, 'ast>,
) {
    let Some(components) = components else {
        let entries = format_once(|f| format_clause_entries(f, clause.entries));
        let content = format_once(|f| format_clause_content(f, clause, &entries));
        group(&wrapped_indent(true, &content)).fmt(f);
        return;
    };

    f.context_mut().set_record_components_group(Some(components));
    let interned = f
        .intern(&format_once(|f| format_clause_entries(f, clause.entries)))
        .expect("a clause has entries");
    f.context_mut().set_record_components_group(None);
    let entries = format_with(|f| f.write_element(interned.clone()));
    let content = format_with(|f| format_clause_content(f, clause, &entries));
    let on_own_line = format_with(|f| group(&wrapped_indent(true, &content)).fmt(f));
    let after_split = format_with(|f| {
        if owes_separator {
            write!(f, [space(), group(&content)]);
        } else {
            on_own_line.fmt(f);
        }
    });
    write!(
        f,
        [
            if_group_breaks(&after_split).with_group_id(Some(components)),
            if_group_fits_on_line(&on_own_line).with_group_id(Some(components)),
        ]
    );
}

/// A clause's keyword and entries: the first entry stays after the keyword,
/// as the OpenJDK draft keeps it, and each other takes its own line when the
/// clause does not fit.
fn format_clause_content<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    clause: FormatDeclarationClause<'_, 'ast>,
    entries: &impl Format<'ast, JavaFormatContext<'ast>>,
) {
    write!(f, [clause.keyword, space()]);
    if clause.entries.len() == 1 {
        entries.fmt(f);
    } else {
        wrapped_indent(true, entries).fmt(f);
    }
}

/// The parameter list and its `throws` or `default` clause.
fn format_declaration_clause<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    previous_end: u32,
    clause: FormatDeclarationClause<'_, 'ast>,
    format_head: impl FnOnce(&mut JavaFormatter<'_, 'ast>) -> Option<GroupId>,
) {
    let mut list = None;
    let mut owes_separator = false;
    let prefix = format_once(|f| {
        list = format_head(f);
        owes_separator = format_clause_comments(f, previous_end);
    });
    let measure_opening_line = if clause.entries.has_text_block() {
        let prefix = prefix.memoized();
        // A line comment moved past `)` ends the line when its suffix is flushed.
        let prefix_breaks = prefix.inspect(f).will_break()
            || f.comments().moved_line_comment_at(previous_end).is_some();
        prefix.fmt(f);
        !prefix_breaks
    } else {
        prefix.fmt(f);
        false
    };

    let entries = format_once(|f| format_clause_entries(f, clause.entries));
    let content = format_once(|f| format_clause_content(f, clause, &entries));
    let content = group(&content);
    let after_head = |content: &dyn Format<'ast, JavaFormatContext<'ast>>,
                      f: &mut JavaFormatter<'_, 'ast>| {
        if owes_separator && measure_opening_line {
            // The value can break after its opening without breaking before `default`.
            let id = f.state().group_id("declaration_clause");
            write!(
                f,
                [
                    group(&wrapped_indent(true, &soft_line_break_or_space()))
                        .with_group_id(Some(id)),
                    line_suffix_boundary(),
                    indent_if_group_breaks(&indent_if_group_breaks(&content, id), id)
                ]
            );
        } else {
            let separator = owes_separator.then_some(soft_line_break_or_space());
            wrapped_indent(true, &format_args!(separator, content)).fmt(f);
        }
    };
    if let Some(list) = list.filter(|_| owes_separator) {
        // A clause after a split list stays on the `)` line.
        let interned = f.intern(&content).expect("a clause has a keyword");
        let clause = format_with(|f| f.write_element(interned.clone()));
        write!(
            f,
            [
                if_group_breaks(&format_args!(space(), clause)).with_group_id(Some(list)),
                if_group_fits_on_line(&format_with(|f| after_head(&clause, f)))
                    .with_group_id(Some(list)),
            ]
        );
    } else {
        after_head(&content, f);
    }
}

/// The comments before a clause's keyword. Their same-line half trails what
/// precedes the keyword, and an own-line comment leads it at the clause indent.
/// A comment after the keyword leads the first entry: `extends /* c */ E`.
///
/// Returns whether the clause still owes its separator.
fn format_clause_comments(f: &mut JavaFormatter<'_, '_>, previous_end: u32) -> bool {
    let keyword_start = f.comments().token_start_after(previous_end);
    let comments = f.comments().comments_before(keyword_start);
    let mut owes_separator = true;
    if !comments.is_empty() {
        write!(
            f,
            [wrapped_indent(
                true,
                &format_once(|f| {
                    owes_separator = write_comments_between_blocks(comments, f);
                })
            )]
        );
    }
    owes_separator
}

fn format_clause_entries<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    entries: FormatDeclarationEntries<'_, 'ast>,
) {
    for index in 0..entries.len() {
        if index > 0 {
            soft_line_break_or_space().fmt(f);
        }
        let has_next = index + 1 < entries.len();
        format_declaration_entry(f, entries, index, has_next);
        if has_next {
            ",".fmt(f);
        }
    }
}

/// One clause entry, carrying the two comment roles every list entry gets: a
/// comment written before the entry leads it, and one written after it trails
/// it. Without them a comment between two entries has no owner, so it surfaces
/// at the next claimed position and documents whatever the declaration prints
/// there.
///
/// `claim_trailing` is false for the entry that ends a clause: what follows it
/// is either the next clause's keyword, whose gap that clause already claims,
/// or the declaration body, whose separator claims the gap outside the clause
/// alignment.
fn format_declaration_entry<'ast>(
    f: &mut JavaFormatter<'_, 'ast>,
    entries: FormatDeclarationEntries<'_, 'ast>,
    index: usize,
    claim_trailing: bool,
) {
    match entries {
        FormatDeclarationEntries::Types(entries) => {
            format_clause_entry(f, &entries.get(index).expect("clause type"), claim_trailing);
        }
        FormatDeclarationEntries::Superclass(entry) => {
            format_clause_entry(f, &entry.expect("superclass"), claim_trailing);
        }
        FormatDeclarationEntries::Names(entries) => {
            format_clause_entry(f, &entries.get(index).expect("clause name"), claim_trailing);
        }
        FormatDeclarationEntries::Value(entry) => {
            format_clause_entry(f, &entry.expect("default value"), claim_trailing);
        }
    }
}

fn format_clause_entry<'ast, T>(f: &mut JavaFormatter<'_, 'ast>, entry: &T, claim_trailing: bool)
where
    T: Format<'ast, JavaFormatContext<'ast>> + GetSpan,
{
    if claim_trailing {
        entry.fmt(f);
    } else {
        format_content_without_comments_after(entry, entry.span().end, f);
    }
}
