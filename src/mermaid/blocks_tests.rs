use super::*;

const CODE: &str = "flowchart TD\n  A --> B\n";

fn one(text: &str) -> Block {
    let found = find(text);
    assert_eq!(found.len(), 1, "{found:?} in {text:?}");
    found.into_iter().next().unwrap()
}

// spec: MERM-008
#[test]
fn merm_008_a_block_of_the_body_is_found_with_its_lines_and_its_code() {
    let b = one("before\n\n```mermaid\nflowchart TD\n  A --> B\n```\n\nafter\n");
    assert_eq!((b.lines, b.code.as_str(), b.level), (2..6, CODE, 0));
}

// spec: MERM-008
#[test]
fn merm_008_a_block_in_a_list_item_is_found_without_the_indentation_of_its_fence() {
    let b = one("- item\n\n  ```mermaid\n  flowchart TD\n    A --> B\n  ```\n- next\n");
    assert_eq!((b.lines, b.code.as_str(), b.level), (2..6, "flowchart TD\n  A --> B\n", 0));
    let b = one("1. item\n   ~~~mermaid\n   flowchart TD\n     A --> B\n   ~~~\n");
    assert_eq!(b.lines, 1..5);
}

// spec: MERM-008
#[test]
fn merm_008_a_block_in_a_quote_or_a_callout_is_found_with_the_marks_taken_off() {
    let b = one("> a quote\n>\n> ```mermaid\n> flowchart TD\n>   A --> B\n> ```\n\nafter\n");
    assert_eq!((b.lines, b.code.as_str(), b.level), (2..6, "flowchart TD\n  A --> B\n", 1));
    let b = one("> [!note] Title\n> text\n> ```mermaid\n> flowchart TD\n>   A --> B\n> ```\n");
    assert_eq!((b.lines, b.level), (2..6, 1));
    let b = one("> outer\n> > ```mermaid\n> > flowchart TD\n> >   A --> B\n> > ```\n");
    assert_eq!((b.lines, b.code.as_str(), b.level), (1..5, "flowchart TD\n  A --> B\n", 2));
}

// spec: MERM-008
#[test]
fn merm_008_a_fence_that_is_text_of_a_code_block_or_not_closed_is_no_block() {
    assert!(find("```text\n> ```mermaid\n> flowchart TD\n> ```\n```\n").is_empty(), "the quote is the text of a code block");
    assert!(find("```md\n```mermaid\nflowchart TD\n```\n```\n").is_empty(), "the text of another block");
    assert!(find("> ```mermaid\n> flowchart TD\n  A --> B\n").is_empty(), "not closed");
    assert!(find("```mermaid\nflowchart TD\n").is_empty(), "not closed");
    assert!(find("```js\nlet a;\n```\n").is_empty(), "another language");
    assert_eq!(find("```mermaid\nflowchart TD\n```\n\n> ```mermaid\n> pie\n> ```\n").len(), 2, "in the order of the text");
}

// spec: MERM-008
#[test]
fn merm_008_a_table_row_is_one_line_and_holds_no_block() {
    assert!(find("| a | b |\n|---|---|\n| ```mermaid flowchart TD``` | x |\n").is_empty());
}
