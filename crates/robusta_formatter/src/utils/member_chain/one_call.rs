use super::groups::{will_break, write_group};
use super::moved_in::BracketsLayouts;
use super::{ClosingBrackets, MemberChain, write_closing_brackets_group};
use crate::JavaLabels;
use crate::formatter::prelude::*;
use robusta_formatter_core::{LabelId, write};
use robusta_span::GetSpan;

impl<'a> MemberChain<'_, 'a> {
    /// Write a chain of one call that
    /// [breaks before it](super::MemberChainLayout::breaks_before_one_call) only
    /// where its line through the call's `(` would not fit otherwise. The
    /// [brackets](Self::brackets) group, if any, is that of the whole chain,
    /// as where it does not break. Where the code after the chain [chooses
    /// among layouts](ClosingBrackets::layouts) for the closing brackets that
    /// end a head that is not a name, the chain writes each of them as it
    /// is measured.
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
        let holds_head = self.head_is_name(f);
        let layouts = self.brackets.and_then(|brackets| brackets.layouts).filter(|_| !holds_head);
        // Where brackets move in, or the code after the chain chooses among
        // layouts, the call is written for more than one of its lines, so it
        // is formatted ahead, after the head.
        let interned =
            (moved_in.is_some() || layouts.is_some()).then(|| (f.intern(head), f.intern(call)));
        // A call that breaks does not fit on one line.
        let layouts =
            layouts.filter(|_| !interned.as_ref().is_some_and(|(_, call)| will_break(call)));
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
            Some(moved_in) => moved_in.write(&content, f),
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
        let (Some(layouts), Some(brackets)) = (layouts, self.brackets) else {
            write!(f, [labelled(LabelId::of(JavaLabels::MemberChain), &chain)]);
            return;
        };
        // The layouts of the code after the chain that decide whether its
        // head's closing brackets break are measured as they print. In those
        // that keep the call flat, the brackets break alone, and the call
        // after them breaks only where it does not fit on its line, never to
        // make room for that code. Otherwise they break where the code stays
        // after them, and stay flat where they are measured flat, with the
        // call after them breaking as after a name.
        let flat_call = format_with(|f| {
            let calls =
                format_with(|f| write!(f, [format_head, group(&format_call).measure_flat()]));
            let calls = group(&calls).with_group_id(Some(brackets.group)).expand_alone();
            moved(&calls, f);
        });
        let joined = format_with(|f| write!(f, [format_head, format_call]));
        let joined = format_with(|f| write_closing_brackets_group(&joined, self.brackets, f));
        let flat = format_with(|f| write!(f, [group(&format_head).measure_flat(), format_call]));
        let flat = format_with(|f| ClosingBrackets::new(brackets.group).write(&flat, false, f));
        // The layout that moves the brackets in and keeps an operator after
        // the call prints the chain as the other layouts that move them in,
        // where the brackets' own group breaks them alone.
        let layouts = BracketsLayouts { joined_operator: None, ..layouts };
        let chain = format_with(|f| layouts.write(&joined, &flat, &chain, f));
        let chain = format_with(|f| match layouts.flat_call {
            Some(id) => write!(
                f,
                [
                    if_group_breaks(&flat_call).with_group_id(Some(id)),
                    if_group_fits_on_line(&chain).with_group_id(Some(id)),
                ]
            ),
            None => chain.fmt(f),
        });
        write!(f, [labelled(LabelId::of(JavaLabels::MemberChain), &chain)]);
    }
}
