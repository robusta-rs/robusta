use robusta_commonmark_java::{
    Arena,
    node::{Node, NodeData},
};

use super::{Tree, children};

/// The text at the span of each node under the root, or below `path`, a child index per level.
fn texts(content: &str, path: &[usize]) -> Vec<String> {
    let arena = Arena::new();
    let tree = Tree::parse(&arena, content);
    let parent = path.iter().fold(tree.root(), |node, index| children(node).nth(*index).unwrap());
    children(parent)
        .filter_map(|node| tree.span(node))
        .map(|range| content[range].to_string())
        .collect()
}

#[test]
fn a_block_spans_its_lines_from_its_indentation() {
    assert_eq!(texts("  a\n  b\n\n  # c\n\n  ***", &[]), ["  a\n  b", "  # c", "  ***"]);
    assert_eq!(texts("[a]: b\n  c\n  ==\nd", &[]), ["[a]: b", "  c\n  ==", "d"]);
    assert_eq!(texts("- a\n\n  b\n- c", &[0]), ["- a\n\n  b", "- c"]);
    assert_eq!(texts("> - a\n>   > b", &[0, 0, 0]), ["a", "> b"]);
}

#[test]
fn a_container_ends_with_its_last_line_that_is_not_blank() {
    assert_eq!(texts("- a\n  \nb", &[]), ["- a", "b"]);
    assert_eq!(texts("> - a\n>  \n> b", &[0]), ["- a", "b"]);
    assert_eq!(texts("> a\n>\n\nb", &[]), ["> a\n>", "b"]);
    // An open fence holds the blank lines to the end of its container.
    assert_eq!(texts("- ```\n  a\n\n\nb", &[]), ["- ```\n  a\n\n", "b"]);
}

#[test]
fn code_spans_its_fences_and_text() {
    let code = |content: &str, path: &[usize]| {
        let arena = Arena::new();
        let tree = Tree::parse(&arena, content);
        let node = path.iter().fold(tree.root(), |node, index| children(node).nth(*index).unwrap());
        let text = tree.code_text(node).map(|range| content[range].to_string());
        (content[tree.span(node).unwrap()].to_string(), text)
    };
    let read = |content: &str, path: &[usize], span: &str, text: Option<&str>| {
        let expected = (span.to_string(), text.map(str::to_string));
        assert_eq!(code(content, path), expected, "{content:?}");
    };

    read("  ~~~ x\n  a\n  ~~~  \nb", &[0], "~~~ x\n  a\n  ~~~  ", Some("  a"));
    read("```\n```", &[0], "```\n```", None);
    read("> ```\n> a\n>\nb", &[0, 0], "```\n> a\n>", Some("> a\n>"));
    read("- > ```\n  > a\nb", &[0, 0, 0, 0], "```\n  > a", Some("  > a"));
    read("a\n\n    b\n\n      c\n    \nd", &[1], "    b\n\n      c", Some("    b\n\n      c"));
    read("-     a\n\n  b", &[0, 0, 0], "    a", Some("-     a"));
}

#[test]
fn spans_count_bytes() {
    assert_eq!(texts("\u{1f600} *x* `\u{e9}`y", &[0]), ["\u{1f600} ", "*x*", " ", "`\u{e9}`", "y"]);
    assert_eq!(
        texts("- \u{1f600}\n  - ```\n    \u{e9}\n    ```", &[0, 0, 1, 0]),
        ["```\n    \u{e9}\n    ```"]
    );
    // commonmark-java starts the second span of the inner quote two columns in, inside the `\u{e9}`.
    let content = "> > foo\nd\u{e9}j\u{e0} vu";
    assert_eq!(texts(content, &[0]), ["> foo\nd\u{e9}j\u{e0} vu"]);
}

/// javadoc turns on tables, and no other extension.
#[test]
fn extensions_are_those_javadoc_turns_on() {
    fn is_text(node: &Node<'_>) -> bool {
        children(node).all(|child| matches!(child.data(), NodeData::Text(_)))
    }
    let arena = Arena::new();

    let table = Tree::parse(&arena, "|a|\n|-|\n|b|").root().get_first_child().unwrap();
    assert!(matches!(table.data(), NodeData::CustomBlock(_)));
    for content in ["~~a~~", "https://example.com", "www.example.com", "[^a]"] {
        let paragraph = Tree::parse(&arena, content).root().get_first_child().unwrap();
        assert!(paragraph.as_paragraph().is_some() && is_text(paragraph), "{content}");
    }
    let item = Tree::parse(&arena, "- [x] a").root().get_first_child().unwrap();
    let paragraph = item.get_first_child().and_then(Node::get_first_child).unwrap();
    assert_eq!(paragraph.get_first_child().unwrap().as_text().unwrap().get_literal(), "[x] a");
}
