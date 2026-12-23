// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/print/arrow_function_expression.rs

use crate::ast_nodes::AstNode;
use crate::ast_nodes::generated::ast_nodes::AstNodeKind;
use crate::formatter::comments::stays_on_operator_line;
use crate::formatter::prelude::*;
use crate::formatter::trivia::FormatTrailingComments;
use crate::print::FormatWrite;
use crate::print::call_like_expression::direct_call::{
    DirectCall, LambdaGroups, direct_call_arguments,
};
use crate::utils::assignment_like::{
    AssignmentLikeLayout, set_operands_layout, set_starting_chain_layout,
    starts_next_line_after_comments,
};
use crate::utils::braced_body::format_head_body;
use robusta_ast::{Comment, Expression, LambdaBody, LambdaExpression, match_expression};
use robusta_formatter_core::{GroupId, format_args, write};
use robusta_span::{GetSpan, Span};

impl<'a> FormatWrite<'a> for AstNode<'_, 'a, LambdaExpression<'a>> {
    fn write(&self, f: &mut JavaFormatter<'_, 'a>) {
        // Handed over by the arguments whose grouped argument this lambda is,
        // or by the assignment-like whose right side it is. The span keys
        // ensure only this lambda can consume them.
        let context = f.context_mut();
        let options = context.take_lambda_options(self.span).unwrap_or_else(|| {
            FormatLambdaExpressionOptions {
                assignment_layout: context.take_assignment_layout(self.span),
                ..FormatLambdaExpressionOptions::default()
            }
        });
        FormatLambdaExpression::new_with_options(self, options).fmt(f);
    }
}

#[derive(Clone, Copy)]
pub struct FormatLambdaExpression<'a, 'b> {
    lambda: &'b AstNode<'b, 'a, LambdaExpression<'a>>,
    options: FormatLambdaExpressionOptions,
}

#[derive(Default, Clone, Copy)]
pub struct FormatLambdaExpressionOptions {
    pub assignment_layout: Option<AssignmentLikeLayout>,
    pub call_argument_layout: Option<GroupedCallArgumentLayout>,
    /// Grouped in a row of an argument list kept in rows. The row ends its
    /// line, so the list's `)` does not follow a grouped last lambda.
    pub in_argument_row: bool,
    /// How the arguments place the lambda, where its body takes the layouts.
    pub placement: Option<LambdaPlacement>,
    // Determine whether the signature and body should be cached.
    pub cache_mode: FunctionCacheMode,
}

/// How an argument list places a lambda that is its grouped last argument.
/// The lambda's formats on the call's line and on a line of its own share it,
/// as its body is formatted once.
#[derive(Clone, Copy)]
pub struct LambdaPlacement {
    pub groups: LambdaGroups,
    /// Whether the lambda is the only argument, which first tries the outer
    /// call's line.
    pub is_only: bool,
    /// Whether it is, and its body is a direct call with arguments to break
    /// between.
    pub has_direct_call: bool,
    /// Whether that call can start beside the `->` on the outer call's line.
    pub opens_beside: bool,
}

impl FormatLambdaExpressionOptions {
    /// Whether the lambda is a grouped last call argument that the list's `)`
    /// follows.
    fn closes_call(self) -> bool {
        self.call_argument_layout.is_some_and(GroupedCallArgumentLayout::is_grouped_last)
            && !self.in_argument_row
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupedCallArgumentLayout {
    /// Group the first call argument.
    GroupedFirstArgument,

    /// Group the last call argument.
    GroupedLastArgument,
}

impl GroupedCallArgumentLayout {
    pub fn is_grouped_first(self) -> bool {
        matches!(self, GroupedCallArgumentLayout::GroupedFirstArgument)
    }

    pub fn is_grouped_last(self) -> bool {
        matches!(self, GroupedCallArgumentLayout::GroupedLastArgument)
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub enum FunctionCacheMode {
    /// Format the body without caching it or retrieving it from the cache.
    #[default]
    NoCache,

    /// Cache the body during the next [formatting](Format::fmt).
    Cache,
}

impl<'a, 'b> FormatLambdaExpression<'a, 'b> {
    pub fn new_with_options(
        lambda: &'b AstNode<'b, 'a, LambdaExpression<'a>>,
        options: FormatLambdaExpressionOptions,
    ) -> Self {
        Self { lambda, options }
    }
}

impl<'a> Format<'a, JavaFormatContext<'a>> for FormatLambdaExpression<'a, '_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let lambda = match LambdaLayout::for_lambda(self.lambda, self.options, f) {
            LambdaLayout::Chain(chain) => return chain.fmt(f),
            LambdaLayout::Single(lambda) => lambda,
        };
        let cache_mode = self.options.cache_mode;
        write!(
            f,
            [
                format_signature(
                    lambda,
                    self.options.call_argument_layout.is_some(),
                    true,
                    cache_mode
                ),
                space(),
                "->"
            ]
        );
        let format_body = format_body(lambda, cache_mode);
        let Some(expression) = lambda.get_expression() else {
            format_body.fmt(f);
            return;
        };

        if body_takes_layouts(lambda, f) {
            write_body_by_layouts(lambda, expression, self.options, None, f);
            write_line_break_before_close(self.options, f);
        } else {
            write_body_below_when_broken(&format_body, self.options, f);
        }
    }
}

/// Writes an expression body that does not take the layouts: after the `->`
/// where it fits, and otherwise on a line of its own, followed by the closing
/// `)` of a last call argument.
fn write_body_below_when_broken<'a>(
    format_body: &impl Format<'a, JavaFormatContext<'a>>,
    options: FormatLambdaExpressionOptions,
    f: &mut JavaFormatter<'_, 'a>,
) {
    write!(
        f,
        [group(&format_args!(
            soft_line_indent_or_space(format_body),
            options.closes_call().then_some(soft_line_break())
        ))]
    );
}

/// Writes the expression body of `lambda` after its `->` by the layouts of an
/// assignment's right side. For the last lambda of a chain, the chain's
/// `signatures` group, once broken, starts the body below them.
fn write_body_by_layouts<'a>(
    lambda: &AstNode<'_, 'a, LambdaExpression<'a>>,
    expression: &Expression<'a>,
    options: FormatLambdaExpressionOptions,
    signatures: Option<GroupId>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let format_body = format_body(lambda, options.cache_mode);
    let placement = options.placement;
    let group_id = placement
        .map_or_else(|| f.state().group_id("lambda_body"), |placement| placement.groups.body);
    let mut keeps_order = false;
    // On the call's line, the body starts below the `->` unless it is a direct
    // call that can start beside it. It is formatted already, for the lambda on
    // a line of its own.
    let on_call_line = options.call_argument_layout.is_some();
    let starts_below = on_call_line && !placement.is_some_and(|placement| placement.opens_beside);
    if !on_call_line {
        let layout = AssignmentLikeLayout::FirstThatFits(group_id);
        if let Some(placement) = placement.filter(|placement| placement.has_direct_call) {
            f.context_mut()
                .push_direct_call(expression.span(), DirectCall::LambdaBody(placement.groups));
            set_starting_chain_layout(expression, layout, f);
            // The width of a single argument orders the layouts on the call's line only.
            keeps_order =
                direct_call_arguments(expression).is_some_and(|arguments| arguments.len() == 1);
        } else {
            set_operands_layout(expression, layout, f);
        }
    }
    let line_break = format_with(|f| {
        group(&indent(&soft_line_break_or_space()))
            .with_group_id(Some(group_id))
            .tries_layouts()
            .keeps_order(keeps_order)
            .should_expand(starts_below)
            .fmt(f);
    });
    if let Some(signatures) = signatures {
        // Either way the break is a group with the layouts' id, whose mode the
        // body reads. Below broken signatures, it breaks alone.
        write!(
            f,
            [
                if_group_fits_on_line(&line_break).with_group_id(Some(signatures)),
                if_group_breaks(
                    &group(&indent(&soft_line_break_or_space()))
                        .with_group_id(Some(group_id))
                        .expand_alone()
                )
                .with_group_id(Some(signatures))
            ]
        );
    } else {
        line_break.fmt(f);
    }
    indent_if_group_breaks(&format_body, group_id).fmt(f);
}

/// Writes the line break between a body that takes the layouts and the closing
/// `)` of a last call argument. That `)` follows the last line of a direct call
/// beside the `->`.
fn write_line_break_before_close(
    options: FormatLambdaExpressionOptions,
    f: &mut JavaFormatter<'_, '_>,
) {
    let Some(placement) = options.placement.filter(|_| options.closes_call()) else { return };
    let line_break = soft_line_break();
    if placement.opens_beside {
        if_group_breaks(&line_break).with_group_id(Some(placement.groups.body)).fmt(f);
    } else {
        line_break.fmt(f);
    }
}

enum LambdaLayout<'a, 'b> {
    /// A lambda whose body is not a lambda.
    Single(&'b AstNode<'b, 'a, LambdaExpression<'a>>),

    /// A chain of at least two lambdas, each the body of the one before,
    /// placed as one lambda whose parameters are the chain's signatures.
    /// Where they do not fit on one line, each lambda takes its own line:
    ///
    /// ```java
    /// Function<A, Function<B, C>> combine =
    ///   first ->
    ///   second ->
    ///     merge(first, second);
    /// ```
    Chain(LambdaChain<'a, 'b>),
}

impl<'a, 'b> LambdaLayout<'a, 'b> {
    /// Determines the layout for the passed lambda. See [LambdaLayout] for a
    /// description of the different layouts.
    fn for_lambda(
        lambda: &'b AstNode<'b, 'a, LambdaExpression<'a>>,
        options: FormatLambdaExpressionOptions,
        f: &JavaFormatter<'_, 'a>,
    ) -> LambdaLayout<'a, 'b> {
        let mut head = None;
        let mut middle = Vec::new();
        let mut current = lambda;
        let is_non_grouped_or_grouped_last_argument = matches!(
            options.call_argument_layout,
            None | Some(GroupedCallArgumentLayout::GroupedLastArgument)
        );

        loop {
            if is_non_grouped_or_grouped_last_argument
                && let AstNodeKind::LambdaExpression(next) = current.body().as_kind()
            {
                if head.is_none() {
                    head = Some(current);
                } else {
                    middle.push(current);
                }

                // In the arena, as it is the parent of the next lambda
                current = next.in_arena(f.allocator());
                continue;
            }
            break match head {
                None => LambdaLayout::Single(current),
                Some(head) => {
                    LambdaLayout::Chain(LambdaChain { head, middle, tail: current, options })
                }
            };
        }
    }
}

struct LambdaChain<'a, 'b> {
    /// The top most lambda in the chain
    head: &'b AstNode<'b, 'a, LambdaExpression<'a>>,

    /// The lambdas in the chain that are neither the first nor the last.
    /// Empty for chains consisting only of two lambdas.
    middle: Vec<&'b AstNode<'b, 'a, LambdaExpression<'a>>>,

    /// The last lambda in the chain
    tail: &'b AstNode<'b, 'a, LambdaExpression<'a>>,

    options: FormatLambdaExpressionOptions,
}

impl<'a, 'b> LambdaChain<'a, 'b> {
    /// Returns an iterator over all lambdas in this chain
    fn lambdas(&self) -> impl Iterator<Item = &'b AstNode<'b, 'a, LambdaExpression<'a>>> {
        use std::iter::once;
        once(self.head).chain(self.middle.iter().copied()).chain(once(self.tail))
    }
}

impl<'a> Format<'a, JavaFormatContext<'a>> for LambdaChain<'a, '_> {
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        let LambdaChain { tail, .. } = *self;

        let is_grouped_call_arg_layout = self.options.call_argument_layout.is_some();

        // A block body opens after the last `->`. An expression body that does
        // not take the layouts takes a line of its own when it breaks, as one
        // lambda's does.
        let body_on_separate_line = tail.get_expression().is_some();

        // An own-line comment before an expression tail body forces the body
        // onto its own line. Before a block, it moves after the `{`.
        let tail_body_has_leading_own_line_comment =
            body_on_separate_line && has_own_line_comment_before_body(tail, f);

        // Each non-tail lambda's "body" is the next lambda in the chain,
        // so this covers own-line comments before any chain link as well as before the tail body.
        let should_expand_grouped_tail = is_grouped_call_arg_layout
            && (tail_body_has_leading_own_line_comment
                || std::iter::once(self.head)
                    .chain(self.middle.iter().copied())
                    .any(|lambda| has_own_line_comment_before_body(lambda, f)));

        // Lambda chains as the right side of an assignment indent the entire
        // signature chain a single level and do _not_ indent a second level
        // for additional signatures after the first:
        //   foo =
        //     a ->
        //     b ->
        //     c ->
        //       0;
        // The chain starts that line itself where the group after the `=`
        // can stay flat; otherwise that group's break starts it.
        let aligns_signatures = self.options.assignment_layout.is_some();
        let starts_own_line =
            matches!(self.options.assignment_layout, Some(AssignmentLikeLayout::FirstThatFits(_)));
        // The body goes one level past the signatures after the first.
        let indents_body = starts_own_line || !aligns_signatures;

        let signatures_id = f.state().group_id("lambda-signatures");
        let format_lambda_signatures = format_with(|f| {
            let join_signatures = format_with(|f| {
                let mut is_first_in_chain = true;
                for lambda in self.lambdas() {
                    // The first comment in the chain gets formatted by the
                    // parent (the generated lambda `fmt`), but the rest of the
                    // lambdas in the chain need to format their comments
                    // manually, since they won't have their own Format node to
                    // handle it.
                    let should_format_comments = !is_first_in_chain
                        && f.context().comments().has_comment_before(lambda.span.start);
                    let is_first = is_first_in_chain;

                    let formatted_signature = format_with(|f| {
                        let format_leading_comments = format_with(|f| {
                            if should_format_comments {
                                // A grouped layout implies that the lambda chain is trying to be rendered
                                // in a condensed, single-line format (at least the signatures, not
                                // necessarily the body). In that case, we _need_ to prevent the leading
                                // comments from inserting line breaks. But if it's _not_ a grouped layout,
                                // then we want to _force_ the line break so that the leading comments
                                // don't inadvertently end up on the previous line after the arrow.
                                if is_grouped_call_arg_layout {
                                    space().fmt(f);
                                } else {
                                    soft_line_break_or_space().fmt(f);
                                }
                                lambda.format_leading_comments(f);
                            }
                        });

                        let start = lambda.span.start;
                        write!(
                            f,
                            [
                                FormatContentWithCacheMode::new(
                                    Span::empty(start),
                                    format_leading_comments,
                                    self.options.cache_mode,
                                ),
                                format_signature(
                                    lambda,
                                    is_grouped_call_arg_layout,
                                    is_first,
                                    self.options.cache_mode
                                )
                            ]
                        );
                    });

                    // Lambda chains indent a second level for every item other than the first:
                    //   a ->
                    //     b ->
                    //     c ->
                    //       0
                    // Because the chain is printed as a flat list, each entry needs to set
                    // its own indention. This ensures that the first item keeps the same
                    // level as the surrounding content, and then each subsequent item has
                    // one additional level, as shown above.
                    if is_first_in_chain || aligns_signatures {
                        is_first_in_chain = false;
                        write!(f, [formatted_signature]);
                    } else {
                        write!(f, [indent(&formatted_signature)]);
                    }

                    // The arrow of the tail is formatted outside of the group to ensure it never
                    // breaks from the body
                    if !std::ptr::eq(lambda, tail) {
                        write!(f, [space(), "->"]);
                    }
                }
            });

            group(&join_signatures).with_group_id(Some(signatures_id)).fmt(f);
        });

        let format_tail_body_inner = format_body(tail, self.options.cache_mode);

        let format_tail_body = format_with(|f| {
            if body_on_separate_line {
                write!(f, [soft_line_indent_or_space(&format_tail_body_inner)]);
            } else {
                format_tail_body_inner.fmt(f);
            }
        });

        let group_id = f.state().group_id("lambda-chain");
        let tail_expression = tail.get_expression().filter(|_| body_takes_layouts(self.head, f));

        let format_inner = format_with(|f| {
            // The signatures are the parameters of the one lambda the chain is placed as.
            if starts_own_line {
                write!(
                    f,
                    [group(&indent(&format_args!(soft_line_break(), format_lambda_signatures)))
                        .with_group_id(Some(group_id))
                        .first_operand()]
                );
            } else {
                write!(
                    f,
                    group(&format_lambda_signatures).with_group_id(Some(group_id)).first_operand()
                );
            }

            write!(f, [space(), "->"]);

            if let Some(expression) = tail_expression {
                let body = format_with(|f| {
                    write_body_by_layouts(tail, expression, self.options, Some(group_id), f);
                });
                if indents_body {
                    write!(f, [indent_if_group_breaks(&body, group_id)]);
                } else {
                    body.fmt(f);
                }
                write_line_break_before_close(self.options, f);
            } else if is_grouped_call_arg_layout {
                // An own-line comment in the chain breaks the body below the
                // last `->` and puts the closing `)` on its own line, as an
                // ungrouped argument would. A block opens after the last `->`,
                // so there the `)` does so only where the signatures break: a
                // block comment before a lambda may join it on one line.
                if should_expand_grouped_tail {
                    let line_break_before_close = format_with(|f| {
                        if body_on_separate_line {
                            soft_line_break().fmt(f);
                        } else {
                            if_group_breaks(&hard_line_break().without_expand_parent())
                                .with_group_id(Some(signatures_id))
                                .fmt(f);
                        }
                    });
                    write!(
                        f,
                        [group(&format_args!(
                            indent_if_group_breaks(&format_tail_body, group_id),
                            self.options.closes_call().then_some(line_break_before_close)
                        ))
                        .should_expand(body_on_separate_line)]
                    );
                } else if body_on_separate_line {
                    write_body_below_when_broken(&format_tail_body_inner, self.options, f);
                } else {
                    write!(f, [group(&format_tail_body)]);
                }
            } else if indents_body {
                write!(f, [indent_if_group_breaks(&format_tail_body, group_id)]);
            } else {
                format_tail_body.fmt(f);
            }
        });

        write!(f, [group(&format_inner)]);
    }
}

/// Whether the expression body of the lambda, or of the last lambda in the
/// chain it starts, takes the layouts of an assignment's right side after its
/// `->`: one that does not [start the next line](starts_next_line_after_comments)
/// anyway. Otherwise the last body starts the next line.
pub fn body_takes_layouts(lambda: &LambdaExpression<'_>, f: &JavaFormatter<'_, '_>) -> bool {
    lambda.get_expression().is_some_and(|body| match body {
        Expression::Lambda(next) => body_takes_layouts(next, f),
        body => !starts_next_line_after_comments(comments_leading_body(lambda, f), Some(body), f),
    })
}

/// Whether the body of the lambda, or of the last lambda in the chain it
/// starts, is a direct call with arguments to break between.
pub fn body_is_breakable_direct_call(lambda: &LambdaExpression<'_>) -> bool {
    lambda.get_expression().is_some_and(|body| match body {
        Expression::Lambda(next) => body_is_breakable_direct_call(next),
        body => direct_call_arguments(body).is_some_and(|arguments| !arguments.is_empty()),
    })
}

/// Whether an own-line comment sits between the lambda's signature and its
/// body, other than one staying before the `->`.
fn has_own_line_comment_before_body(
    lambda: &LambdaExpression<'_>,
    f: &JavaFormatter<'_, '_>,
) -> bool {
    comments_leading_body(lambda, f).any(Comment::followed_by_newline)
}

/// The comments between the lambda's signature and its body, other than
/// those staying before the `->`.
///
/// Queried by position because as a grouped call argument this decision runs
/// again in the re-format pass, after the first pass claimed the comments.
fn comments_leading_body<'f>(
    lambda: &LambdaExpression<'_>,
    f: &'f JavaFormatter<'_, '_>,
) -> impl Iterator<Item = &'f Comment> + Clone {
    let comments = f.comments();
    let signature_end = lambda.params.span.end;
    let arrow_start = comments.position_after_character(signature_end, b'-') - 1;
    comments
        .all_comments_in_range(signature_end, body_span(lambda).start)
        .skip_while(move |comment| comment.span.start < arrow_start && stays_before_arrow(comment))
}

/// Whether `comment`, from the run before a lambda's `->`, stays there. A line
/// comment would need a line break before the `->`, so it leads the body with
/// the comments after the `->`.
fn stays_before_arrow(comment: &Comment) -> bool {
    comment.is_block() && stays_on_operator_line(comment)
}

/// The lambda's body. A block places the comments before its `{` through
/// [`format_head_body`].
fn format_body<'a, 'b>(
    lambda: &'b AstNode<'b, 'a, LambdaExpression<'a>>,
    cache_mode: FunctionCacheMode,
) -> impl Format<'a, JavaFormatContext<'a>> + 'b {
    let content = format_with(move |f| {
        let body = lambda.body();
        match body.as_block() {
            Some(block) => format_head_body(&block, f),
            None => body.fmt(f),
        }
    });
    FormatContentWithCacheMode::new(body_span(lambda), content, cache_mode)
}

fn body_span(lambda: &LambdaExpression<'_>) -> Span {
    match &lambda.body {
        LambdaBody::Block(block) => block.span,
        it @ match_expression!(LambdaBody) => it.to_expression().span(),
    }
}

/// Writes the lambda's parameters and the comments before its `->`.
///
/// Formats the parameters without any soft line breaks if `is_grouped_call_argument` is `true`
/// so that the parameters are kept on the same line.
fn format_signature<'a, 'b>(
    lambda: &'b AstNode<'b, 'a, LambdaExpression<'a>>,
    is_grouped_call_argument: bool,
    is_first_in_chain: bool,
    cache_mode: FunctionCacheMode,
) -> impl Format<'a, JavaFormatContext<'a>> + 'b {
    format_with(move |f| {
        let header_span = lambda.params.span;
        let content = format_with(|f| group(&lambda.params()).first_operand().fmt(f));
        let format_head = FormatContentWithCacheMode::new(header_span, content, cache_mode);

        if is_grouped_call_argument {
            // The first lambda's soft lines have already been removed in the call arguments.
            if is_first_in_chain {
                write!(f, format_head);
            } else {
                write!(f, [space()]);
                f.remove_soft_lines(|f| write!(f, format_head));
            }
        } else {
            write!(
                f,
                [
                    // This soft break is placed outside of the group to ensure
                    // that the parameter group only tries to write on a single
                    // line and can't break pre-emptively without also causing
                    // the parent (i.e., this LambdaChain) to break first.
                    (!is_first_in_chain).then_some(soft_line_break_or_space()),
                    format_head
                ]
            );
        }

        // Comments before `->` that stay on the signature's line trail it, and the rest lead the body.
        let comments_before_arrow = format_with(|f| {
            let comments = f.comments().comments_before_character(header_span.end, b'-');
            let count = comments.iter().take_while(|comment| stays_before_arrow(comment)).count();
            FormatTrailingComments::Comments(&comments[..count]).fmt(f);
        });
        write!(
            f,
            [FormatContentWithCacheMode::new(lambda.span, comments_before_arrow, cache_mode)]
        );
    })
}

// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/print/function.rs
/// A wrapper that formats content and caches the result based on the given cache mode.
///
/// A grouped call argument is formatted again for each layout the arguments try,
/// but a comment can only be printed once. The first formatting caches its
/// result, and the later ones reuse it.
pub struct FormatContentWithCacheMode<T> {
    key: Span,
    content: T,
    cache_mode: FunctionCacheMode,
}

impl<T> FormatContentWithCacheMode<T> {
    pub fn new(key: Span, content: T, cache_mode: FunctionCacheMode) -> Self {
        Self { key, content, cache_mode }
    }
}

impl<'a, T> Format<'a, JavaFormatContext<'a>> for FormatContentWithCacheMode<T>
where
    T: Format<'a, JavaFormatContext<'a>>,
{
    fn fmt(&self, f: &mut JavaFormatter<'_, 'a>) {
        if matches!(self.cache_mode, FunctionCacheMode::NoCache) {
            self.content.fmt(f);
        } else if let Some(grouped) = f.context().get_cached_element(&self.key) {
            f.write_element(grouped);
        } else if let Some(grouped) = f.intern(&self.content) {
            f.context_mut().cache_element(&self.key, grouped.clone());
            f.write_element(grouped);
        }
    }
}
