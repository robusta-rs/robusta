// Adapted from https://github.com/oxc-project/oxc/blob/050d1328112e3546635fe7352b726995fa2524ef/crates/oxc_formatter/src/formatter/context.rs

use robusta_allocator::Allocator;
use robusta_ast::CompilationUnit;
use robusta_formatter_core::{FormatContext, FormatElement, GroupId, SourceText};
use robusta_span::{GetSpan, Span};
use rustc_hash::FxHashMap;

use crate::Options;
use crate::formatter::Comments;
use crate::formatter::javadoc::JavadocDeclarations;
use crate::print::call_like_expression::direct_call::DirectCall;
use crate::print::lambda_expression::FormatLambdaExpressionOptions;
use crate::utils::assignment_like::AssignmentLikeLayout;
use crate::utils::member_chain::{CastGroups, ClosingBrackets, MovedInBrackets, MovedInOperand};
use crate::utils::operator_indent::OperatorIndent;

pub struct JavaFormatContext<'a> {
    /// The file being formatted, as mechanical offset-keyed access. It sits
    /// here rather than under the comment cursor because comment state and
    /// source access are siblings: a printer that needs a byte range is not
    /// asking the cursor anything.
    pub source_text: SourceText<'a>,
    pub comments: Comments<'a, 'a>,
    pub options: Options,
    pub(crate) is_snippet: bool,
    /// Content formatted once and written again by a later layout attempt,
    /// whose comments can only be printed once.
    pub cached_elements: FxHashMap<Span, FormatElement<'a>>,
    /// One-shot handoff of the assignment layout to the lambda or binary expression on the right
    /// side of an assignment-like, or to the binary expression after a `->`, keyed by its span so
    /// no other node can consume it. Set before formatting that code, taken by its `write`.
    assignment_layout: Option<(Span, AssignmentLikeLayout)>,
    /// One-shot handoff of an argument list's options to its grouped lambda, keyed by the lambda's
    /// span, across the passes of the argument and the casts and parentheses around the lambda.
    lambda_options: Option<(Span, FormatLambdaExpressionOptions)>,
    /// Handoff to the arguments of a direct call, keyed by the call's span. The
    /// last one is taken first, as the call's receiver can hold such calls too.
    direct_calls: Vec<(Span, DirectCall)>,
    /// While a record's clause formats, the group of the record's components.
    /// The clause's type argument lists wrap differently once it breaks, and
    /// they sit behind generated node passes that take no arguments.
    record_components_group: Option<GroupId>,
    /// One-shot handoff of a group id to the last operand of a header's
    /// binary condition, keyed by its span. The body without braces after
    /// the header stays on the line of the operand's closing brackets where
    /// that group breaks.
    last_condition_operand: Option<(Span, GroupId)>,
    /// One-shot handoff of a group id to a method chain, a cast, or an
    /// assignment, keyed by its span, for the group that breaks where the
    /// closing brackets that end it start its last line. The code after it
    /// follows them where it does.
    closing_brackets_group: Option<(Span, ClosingBrackets)>,
    /// One-shot handoff to the binary expression that is the first operand of
    /// another or a conditional's test, keyed by its span: how far the
    /// operators around it indent past its first line.
    operators_around: Option<(Span, OperatorIndent)>,
    /// The operand whose closing brackets move in while the code around it
    /// formats, taken by the binary expression, chain, cast, or assignment it
    /// starts.
    pub(crate) moved_in_operand: Option<MovedInOperand>,
    /// One-shot handoffs to the casts before an operand's closing brackets,
    /// keyed by their spans, of the groups that decide how each breaks.
    cast_groups: FxHashMap<Span, CastGroups>,
    /// The brackets that end a broken method chain's head while it formats.
    pub(crate) moved_in_brackets: Option<MovedInBrackets>,
    /// End of the body followed by `else` or a `do`'s `while`.
    pub(crate) continuation_body_end: Option<u32>,
    /// End of the unbraced body being formatted.
    pub(crate) unbraced_body_end: Option<u32>,
}

impl<'a> JavaFormatContext<'a> {
    pub(crate) fn new(
        allocator: &'a Allocator,
        unit: &'a CompilationUnit<'a>,
        options: &Options,
    ) -> Self {
        let source_text = SourceText::new(unit.source_text);
        let mut comments = Comments::new(source_text, &unit.comments);
        if options.javadoc.is_some() {
            comments = comments
                .with_declarations(JavadocDeclarations::collect(unit))
                .with_markdown_javadoc_runs(allocator);
        }
        Self {
            source_text,
            comments,
            options: options.clone(),
            is_snippet: false,
            cached_elements: FxHashMap::default(),
            assignment_layout: None,
            lambda_options: None,
            direct_calls: Vec::new(),
            record_components_group: None,
            last_condition_operand: None,
            closing_brackets_group: None,
            operators_around: None,
            moved_in_operand: None,
            cast_groups: FxHashMap::default(),
            moved_in_brackets: None,
            continuation_body_end: None,
            unbraced_body_end: None,
        }
    }

    pub fn comments(&self) -> &Comments<'a, 'a> {
        &self.comments
    }

    pub fn comments_mut(&mut self) -> &mut Comments<'a, 'a> {
        &mut self.comments
    }

    pub fn source_text(&self) -> SourceText<'a> {
        self.source_text
    }

    /// Returns the cached formatted element for the given key.
    pub(crate) fn get_cached_element<T: GetSpan>(&self, key: &T) -> Option<FormatElement<'a>> {
        self.cached_elements.get(&key.span()).cloned()
    }

    /// Caches the formatted element for the given key.
    pub(crate) fn cache_element<T: GetSpan>(&mut self, key: &T, formatted: FormatElement<'a>) {
        self.cached_elements.insert(key.span(), formatted);
    }

    /// See the [`Self::assignment_layout`] field.
    pub(crate) fn set_assignment_layout(&mut self, span: Span, layout: AssignmentLikeLayout) {
        debug_assert!(
            self.assignment_layout.is_none(),
            "a previous assignment layout was not taken"
        );
        self.assignment_layout = Some((span, layout));
    }

    /// See the [`Self::assignment_layout`] field.
    pub(crate) fn take_assignment_layout(&mut self, span: Span) -> Option<AssignmentLikeLayout> {
        match self.assignment_layout {
            Some((key, layout)) if key == span => {
                self.assignment_layout = None;
                Some(layout)
            }
            _ => None,
        }
    }

    /// See the [`Self::lambda_options`] field.
    pub(crate) fn set_lambda_options(
        &mut self,
        span: Span,
        options: FormatLambdaExpressionOptions,
    ) {
        debug_assert!(self.lambda_options.is_none(), "previous lambda options were not taken");
        self.lambda_options = Some((span, options));
    }

    /// See the [`Self::lambda_options`] field.
    pub(crate) fn take_lambda_options(
        &mut self,
        span: Span,
    ) -> Option<FormatLambdaExpressionOptions> {
        self.lambda_options.take_if(|(key, _)| *key == span).map(|(_, options)| options)
    }

    /// See the [`Self::direct_calls`] field.
    pub(crate) fn push_direct_call(&mut self, span: Span, call: DirectCall) {
        self.direct_calls.push((span, call));
    }

    /// See the [`Self::direct_calls`] field.
    pub(crate) fn direct_call(&self, span: Span) -> Option<DirectCall> {
        self.direct_calls.last().filter(|(key, _)| *key == span).map(|&(_, call)| call)
    }

    /// See the [`Self::direct_calls`] field.
    pub(crate) fn take_direct_call(&mut self, span: Span) -> Option<DirectCall> {
        self.direct_calls.pop_if(|(key, _)| *key == span).map(|(_, call)| call)
    }

    /// See the [`Self::record_components_group`] field.
    pub(crate) fn record_components_group(&self) -> Option<GroupId> {
        self.record_components_group
    }

    /// See the [`Self::record_components_group`] field.
    pub(crate) fn set_record_components_group(&mut self, group: Option<GroupId>) {
        self.record_components_group = group;
    }

    /// See the [`Self::last_condition_operand`] field. Returns the handoff
    /// that `operand` replaces, which a nested header restores once its
    /// condition formats.
    pub(crate) fn replace_last_condition_operand(
        &mut self,
        operand: Option<(Span, GroupId)>,
    ) -> Option<(Span, GroupId)> {
        std::mem::replace(&mut self.last_condition_operand, operand)
    }

    /// See the [`Self::last_condition_operand`] field.
    pub(crate) fn take_last_condition_operand(&mut self, span: Span) -> Option<GroupId> {
        self.last_condition_operand.take_if(|(key, _)| *key == span).map(|(_, group)| group)
    }

    /// See the [`Self::closing_brackets_group`] field. Returns the handoff
    /// that `owner` replaces, which a nested operand restores once it formats.
    pub(crate) fn replace_closing_brackets_group(
        &mut self,
        owner: Option<(Span, ClosingBrackets)>,
    ) -> Option<(Span, ClosingBrackets)> {
        std::mem::replace(&mut self.closing_brackets_group, owner)
    }

    /// See the [`Self::closing_brackets_group`] field. The group handed to
    /// the chain, cast, or assignment at `span`, which an operator nested in
    /// the operand shares, as the same brackets end both operands.
    pub(crate) fn closing_brackets_group(&self, span: Span) -> Option<ClosingBrackets> {
        self.closing_brackets_group.filter(|(key, _)| *key == span).map(|(_, group)| group)
    }

    /// See the [`Self::closing_brackets_group`] field.
    pub(crate) fn take_closing_brackets_group(&mut self, span: Span) -> Option<ClosingBrackets> {
        self.closing_brackets_group.take_if(|(key, _)| *key == span).map(|(_, group)| group)
    }

    /// See the [`Self::operators_around`] field.
    pub(crate) fn set_operators_around(&mut self, span: Span, operators: OperatorIndent) {
        self.operators_around = Some((span, operators));
    }

    /// See the [`Self::operators_around`] field.
    pub(crate) fn take_operators_around(&mut self, span: Span) -> Option<OperatorIndent> {
        self.operators_around.take_if(|(key, _)| *key == span).map(|(_, operators)| operators)
    }

    /// See the [`Self::moved_in_operand`] field.
    pub(crate) fn take_moved_in_operand(&mut self, span: Span) -> Option<MovedInOperand> {
        self.moved_in_operand.take_if(|moved_in| moved_in.span == span)
    }

    /// The [`Self::moved_in_operand`] that the expression at `span` starts
    /// with, not one whose arguments hold that expression.
    pub(crate) fn moved_in_operand_in(&self, span: Span) -> Option<MovedInOperand> {
        self.moved_in_operand.filter(|moved_in| span.contains_inclusive(moved_in.span))
    }

    /// See the [`Self::cast_groups`] field.
    pub(crate) fn set_cast_groups(&mut self, span: Span, groups: CastGroups) {
        self.cast_groups.insert(span, groups);
    }

    /// See the [`Self::cast_groups`] field.
    pub(crate) fn take_cast_groups(&mut self, span: Span) -> Option<CastGroups> {
        self.cast_groups.remove(&span)
    }

    /// How the arguments of the call at `span`, or the array initializer
    /// there, move in where they break.
    pub(crate) fn moved_in_brackets(&self, span: Span) -> Option<MovedInBrackets> {
        self.moved_in_brackets.filter(|brackets| brackets.span == span)
    }
}

impl FormatContext for JavaFormatContext<'_> {
    type Options = Options;

    fn options(&self) -> &Self::Options {
        &self.options
    }

    fn source_code(&self) -> &str {
        &self.source_text
    }
}
