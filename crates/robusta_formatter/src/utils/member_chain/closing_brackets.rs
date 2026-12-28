use super::MemberChain;
use super::moved_in::write_moved_in;
use crate::formatter::prelude::*;
use robusta_formatter_core::{GroupId, write};
use robusta_span::Span;

/// The group that breaks where closing brackets start the last line of the
/// code it holds, which the code after them reads to follow them.
#[derive(Clone, Copy)]
pub struct ClosingBrackets {
    pub group: GroupId,
    /// The layouts of the code after the brackets that decide whether they
    /// break, where it chooses among layouts.
    pub layouts: Option<BracketsLayouts>,
}

/// The groups that tell closing brackets which layout of the code after
/// them prints, each broken only in its own layout. In the other layouts
/// the brackets break where they do not fit.
#[derive(Clone, Copy)]
pub struct BracketsLayouts {
    /// The layout that keeps the code after the brackets on their line. It
    /// is measured with them broken, so it prints them broken.
    pub joined: GroupId,
    /// The layout that breaks the code after the brackets as it breaks
    /// without them. It is measured with them flat, so it is chosen only
    /// where they fit flat.
    pub flat: GroupId,
    /// Where the last call of a chain of
    /// [one](super::moved_in::one_call_after_brackets) or
    /// [two calls](super::moved_in::two_call_chain) follows the brackets, the
    /// group that breaks in the layouts that keep that call flat, which are
    /// tried first: it breaks only where it does not fit on its line, never to
    /// make room for the code after it.
    pub flat_call: Option<GroupId>,
    /// Where an operator after a call on the brackets' line stays there only
    /// where it fits, the group that breaks in the layout that moves them in
    /// and keeps it there. Measured as it prints, they break there as where
    /// the code stays after them.
    pub joined_operator: Option<GroupId>,
    /// Where an operator after a call on the brackets' line stays there only
    /// where it fits, the group that breaks in the layouts that put it on a
    /// line of its own, with the brackets moved in to line up with it.
    pub own_line: Option<GroupId>,
}

impl BracketsLayouts {
    /// Writes `joined`, `flat`, or `other`, as the layout that prints is the
    /// joined one or the one with the operator after them joined, the flat
    /// one, or another.
    pub fn write<'a>(
        self,
        joined: &impl Format<'a, JavaFormatContext<'a>>,
        flat: &impl Format<'a, JavaFormatContext<'a>>,
        other: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let not_joined = format_with(|f| {
            write!(
                f,
                [
                    if_group_breaks(flat).with_group_id(Some(self.flat)),
                    if_group_fits_on_line(other).with_group_id(Some(self.flat)),
                ]
            );
        });
        let not_joined = format_with(|f| match self.joined_operator {
            Some(id) => write!(
                f,
                [
                    if_group_breaks(joined).with_group_id(Some(id)),
                    if_group_fits_on_line(&not_joined).with_group_id(Some(id)),
                ]
            ),
            None => not_joined.fmt(f),
        });
        write!(
            f,
            [
                if_group_breaks(joined).with_group_id(Some(self.joined)),
                if_group_fits_on_line(&not_joined).with_group_id(Some(self.joined)),
            ]
        );
    }
}

impl ClosingBrackets {
    /// The brackets of the group `id`, whatever the layout.
    pub const fn new(group: GroupId) -> Self {
        Self { group, layouts: None }
    }

    /// Writes `content` in the brackets' group, which is a
    /// [first operand](robusta_formatter_core::builders::Group::first_operand)
    /// where `first_operand` says so.
    pub fn write<'a>(
        self,
        content: &impl Format<'a, JavaFormatContext<'a>>,
        first_operand: bool,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let Some(layouts) = self.layouts else {
            self.group(content, first_operand).fmt(f);
            return;
        };
        let content = f.intern(content);
        let content = format_with(|f| {
            if let Some(content) = &content {
                f.write_element(content.clone());
            }
        });
        // Broken, the group does not break the groups around it, which
        // print it only in the joined layout.
        let joined = self.group(&content, first_operand).expand_alone();
        let flat = self.group(&content, first_operand).measure_flat();
        let other = self.group(&content, first_operand);
        layouts.write(&joined, &flat, &other, f);
    }

    /// Writes the group with no content, broken as `breaks` says, before a call
    /// that the layout around it measures. A group around a call that holds a
    /// body would measure all of the call broken.
    pub(super) fn write_before(self, breaks: bool, f: &mut JavaFormatter<'_, '_>) {
        let empty = format_with(|_| {});
        let empty = group(&empty).with_group_id(Some(self.group));
        if breaks { empty.expand_alone() } else { empty }.fmt(f);
    }

    fn group<'c, 'a>(
        self,
        content: &'c impl Format<'a, JavaFormatContext<'a>>,
        first_operand: bool,
    ) -> robusta_formatter_core::builders::Group<'c, 'a, JavaFormatContext<'a>> {
        let group = group(content).with_group_id(Some(self.group));
        if first_operand { group.first_operand() } else { group }
    }
}

impl<'a> MemberChain<'_, 'a> {
    /// Writes a chain of only two calls, `head` and `call`, that does not
    /// break between them, with its closing brackets moved in where the code
    /// after it takes its own line. Their group is that of the whole chain, or
    /// where the chain [closes in its last call](Self::closes_in_its_last_call)
    /// that of the call, as in a longer chain, so a head that breaks does not
    /// break it.
    pub(super) fn write_inside_calls(
        &self,
        head: &impl Format<'a, JavaFormatContext<'a>>,
        call: &impl Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        let (call_brackets, chain_brackets) = match self.brackets {
            Some(_) if self.closes_in_its_last_call(f) => (self.brackets, None),
            brackets => (None, brackets),
        };
        let call = format_with(|f| write_closing_brackets_group(call, call_brackets, f));
        let calls = format_with(|f| write!(f, [head, call]));
        let calls = format_with(|f| write_moved_in(&calls, self.moved_in_operand, f));
        write_closing_brackets_group(&calls, chain_brackets, f);
    }
}

/// The arguments of a call, or an array initializer, that end a broken
/// chain's head where they break onto lines of their own. Broken that way,
/// they move in to line up with the chain's lines after them.
#[derive(Clone, Copy)]
pub struct MovedInBrackets {
    /// The call or the array initializer.
    pub span: Span,
    /// Whether the chain takes a header condition's double indent.
    pub dart: bool,
    /// The group that breaks after an operator, where the brackets end the
    /// head only once it breaks.
    pub where_broken: Option<GroupId>,
}

/// Write `brackets`, the arguments of the call at `span` or the array
/// initializer there, moved in where they end a broken chain's head.
pub fn write_moved_in_brackets<'a>(
    span: Span,
    brackets: &impl Format<'a, JavaFormatContext<'a>>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    let Some(moved_in) = f.context().moved_in_brackets(span) else {
        brackets.fmt(f);
        return;
    };
    let Some(id) = moved_in.where_broken else {
        wrapped_indent(moved_in.dart, brackets).fmt(f);
        return;
    };
    let Some(brackets) = f.intern(brackets) else { return };
    let brackets = format_with(|f| f.write_element(brackets.clone()));
    write!(
        f,
        [
            if_group_breaks(&wrapped_indent(moved_in.dart, &brackets)).with_group_id(Some(id)),
            if_group_fits_on_line(&brackets).with_group_id(Some(id)),
        ]
    );
}

/// Writes `content` in the group of `brackets`, where there is one, for the
/// code after a chain or cast whose closing brackets start its last line
/// where that group breaks.
pub fn write_closing_brackets_group<'a>(
    content: &impl Format<'a, JavaFormatContext<'a>>,
    brackets: Option<ClosingBrackets>,
    f: &mut JavaFormatter<'_, 'a>,
) {
    match brackets {
        Some(brackets) => brackets.write(content, false, f),
        None => content.fmt(f),
    }
}
