use super::{MemberChain, groups::write_group, write_closing_brackets_group};
use crate::JavaLabels;
use crate::formatter::prelude::*;
use robusta_formatter_core::{LabelId, write};
use robusta_span::GetSpan;

impl<'a> MemberChain<'_, 'a> {
    /// Write a chain of one call that
    /// [breaks before it](super::MemberChainLayout::breaks_before_one_call) only
    /// where its line through the call's `(` would not fit otherwise. The
    /// [brackets](Self::brackets) group, if any, is that of the whole chain,
    /// as where it does not break.
    pub(super) fn write_one_call(
        &self,
        head: &dyn Format<'a, JavaFormatContext<'a>>,
        call: &dyn Format<'a, JavaFormatContext<'a>>,
        f: &mut JavaFormatter<'_, 'a>,
    ) {
        // Where an operator after the chain takes its own line, the closing
        // brackets that end the chain move in with the lines inside them. A
        // call on its own line lines up with that operator already.
        let moved_in = f.context_mut().take_moved_in_operand(self.root().span());
        // Where brackets move in, the call is written for both of its lines,
        // so it is formatted ahead, after the head.
        let interned = moved_in.map(|_| (f.intern(head), f.intern(call)));
        let format_head = format_with(|f| match &interned {
            Some((head, _)) => write_group(f, head),
            None => head.fmt(f),
        });
        let format_call = format_with(|f| match &interned {
            Some((_, call)) => write_group(f, call),
            None => call.fmt(f),
        });
        let moved = |content: &dyn Format<'a, JavaFormatContext<'a>>,
                     f: &mut JavaFormatter<'_, 'a>| match moved_in {
            Some(moved_in) => moved_in.indent.write(&content, f),
            None => content.fmt(f),
        };
        let id = f.state().group_id("member_chain_call");
        let line = soft_line_break();
        let line = wrapped_indent(self.dart(), &line);
        let own_line = format_with(|f| {
            let call = indent_if_group_breaks(&format_call, id);
            if self.dart() {
                write!(f, [indent_if_group_breaks(&call, id)]);
            } else {
                write!(f, [call]);
            }
        });
        // The group breaks where the line through the call's first line break
        // does not fit, and only once every break outside it has been tried.
        // It holds a head that is a name, so the head breaks only once the
        // call is on its own line. Brackets in the head break first, and the
        // call stays after them where it fits.
        let holds_head = self.head_is_name(f);
        let chain = format_with(|f| {
            if holds_head {
                let head_and_line = format_with(|f| write!(f, [format_head, line]));
                write!(f, [group(&head_and_line).with_group_id(Some(id)).last_resort()]);
            } else {
                moved(&format_head, f);
                write!(f, [group(&line).with_group_id(Some(id)).last_resort()]);
            }
            if moved_in.is_some() {
                write!(
                    f,
                    [
                        if_group_breaks(&own_line).with_group_id(Some(id)),
                        if_group_fits_on_line(&format_with(|f| moved(&format_call, f)))
                            .with_group_id(Some(id)),
                    ]
                );
            } else {
                write!(f, [own_line]);
            }
        });
        let chain = format_with(|f| write_closing_brackets_group(&chain, self.brackets, f));
        write!(f, [labelled(LabelId::of(JavaLabels::MemberChain), &chain)]);
    }
}
