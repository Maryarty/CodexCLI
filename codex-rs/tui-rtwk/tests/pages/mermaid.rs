// test root: pages
//! Native Mermaid rendering inside agent message cells through `MarkdownView::mermaid`.

use codex_tui_core::app::Command;
use codex_tui_core::app::effects::Ask;
use serde_json::json;

use crate::kit::{Owner, Renderers, Screen};

/// One completed turn whose assistant answer is `markdown`.
fn script(markdown: &str) -> &'static str {
    let item = json!({
        "type": "agentMessage", "moderation": null, "id": "msg-1", "text": markdown,
        "phase": "final_answer", "memoryCitation": null, "delivery": null, "questions": null,
        "startedAtMs": null, "completedAtMs": null,
    });
    let turn = json!({
        "method": "turn/completed",
        "params": {"threadId": "thread-1", "turn": {
            "id": "turn-1", "rootTurnId": null, "items": [item], "itemsView": "summary",
            "status": "completed", "error": null, "startedAt": null, "completedAt": null,
            "durationMs": null,
        }},
    });
    let text = format!(
        "{}\n{}\n",
        r#"{"step": "seed", "seed": "session", "thread": "thread-1"}"#,
        json!({"step": "notify", "message": turn}),
    );
    Box::leak(text.into_boxed_str())
}

fn cell_of(s: &Screen, needle: &str) -> (u16, u16) {
    for (y, row) in s.rows().iter().enumerate() {
        if let Some(byte) = row.find(needle) {
            let x = row[..byte].chars().count();
            if let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) {
                return (x, y);
            }
        }
    }
    panic!("no `{needle}` on the screen:\n{}", s.text());
}

#[test]
fn a_flowchart_in_an_agent_cell_is_drawn_natively() {
    let markdown = "Before.\n\n```mermaid\nflowchart LR\nA[Request] --> B[Reply]\n```\n\nAfter.\n";
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .script(script(markdown))
        .open();
    s.wait_for("After.");
    s.assert_contains("Before.");
    s.assert_contains("Request");
    s.assert_contains("Reply");
    s.assert_contains("┌");
    s.assert_absent("flowchart LR");
    s.assert_absent("```mermaid");
}

#[test]
fn copying_a_drawn_mermaid_diagram_returns_the_fence_source() {
    let source = "graph LR\nA[Request] --> B[Reply]";
    let markdown = format!("```mermaid\n{source}\n```\n");
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .script(script(&markdown))
        .open();
    s.wait_for("Reply");
    s.assert_contains("┌");
    s.assert_absent("graph LR");

    // Dragging across the drawn diagram copies its fence source (`CopyMode::Source`).
    let (x1, y1) = cell_of(&s, "Request");
    let (x2, y2) = cell_of(&s, "Reply");
    s.drag(x1, y1, x2 + 4, y2);
    let copied: Vec<String> = s
        .commands()
        .into_iter()
        .filter_map(|command| match command {
            Command::Effect {
                ask: Ask::Copy { text, .. },
                ..
            } => Some(text),
            _ => None,
        })
        .collect();
    assert_eq!(copied, [source]);

    // Copy mode (`/copy` on an owned transcript) also returns the fence source.
    let mut owned = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .owned_transcript()
        .script(script(&markdown))
        .open();
    owned.wait_for("Reply");
    owned.assert_contains("┌");
    owned.assert_absent("graph LR");
    owned.type_text("/copy").keys("enter");
    owned.keys("up");
    owned.assert_contains("Copy code block");
    owned.keys("enter");
    owned.assert_copy_asked(&format!("{source}\n"));
}

#[test]
fn disabled_mermaid_preference_keeps_the_fence_source() {
    let markdown = "```mermaid\nflowchart LR\nA[Request] --> B[Reply]\n```\n";
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .script(script(markdown))
        .open();
    s.wait_for("Reply");
    s.assert_contains("┌");
    s.rendering(Renderers {
        mermaid: false,
        ..Renderers::default()
    });
    s.assert_in_order(&["flowchart LR", "A[Request] --> B[Reply]"]);
    s.assert_absent("┌");
}

#[test]
fn an_invalid_or_narrow_mermaid_fence_falls_back_in_the_agent_cell() {
    let invalid = "```mermaid\nflowchart TD\n  A[unclosed\n```\n";
    let mut s = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .script(script(invalid))
        .open();
    s.wait_for("A[unclosed");
    s.assert_contains("mermaid:");
    s.assert_contains("A[unclosed");

    let valid = "```mermaid\nflowchart LR\n  A([Start]) --> B{Ready?}\n  B -->|Yes| C[Run]\n```\n";
    let mut narrow = Screen::build(Owner::ChatLive)
        .size(80, 24)
        .script(script(valid))
        .open();
    narrow.wait_for("Start");
    narrow.assert_contains("┌");
    narrow.assert_absent("flowchart LR");

    narrow.resize(11, 40);
    narrow.assert_in_order(&["mermaid:", "too", "wide:", "needs", "1 │", "2 │", "3 │"]);
    narrow.assert_absent("┌");
}
