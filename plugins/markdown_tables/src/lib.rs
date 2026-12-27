// SPDX-License-Identifier: GPL-3.0-or-later
//! MarkdownTables for PhoeCord, after Equicord's `src/equicordplugins/markdownTables`:
//! Vencord, a Discord client mod
//! Copyright (c) 2026 Vendicated and contributors
//!
//! A package cannot draw, so the text of the message is changed on its way to the client.

mod table;

use common::{child, id_of, items, set_text, text, with_forwards};
use phoecord::{Event, Manifest, Outcome, Plugin, Tree, host};

struct MarkdownTables;

#[phoecord::plugin]
impl Plugin for MarkdownTables {
    fn new() -> Self {
        MarkdownTables
    }

    fn manifest(&mut self) -> Manifest {
        phoecord::manifest(
            "markdown_tables",
            "MarkdownTables",
            "Shows Markdown tables in messages from other people as aligned columns",
        )
    }

    fn on_event(&mut self, event: Event) -> Outcome {
        let (mut tree, messages) = match event {
            Event::Dispatch(d) => {
                let message = child(&d.payload, 0, "d");
                (d.payload, message.into_iter().collect())
            }
            Event::RestResponse(r) => {
                let messages = items(&r.body, 0);
                (r.body, messages)
            }
            _ => return Outcome::pass(),
        };
        // Until the account is known no message can be told from the user's own.
        let Some(me) = host::self_id() else {
            return Outcome::pass();
        };
        let mut changed = false;
        for message in messages {
            changed |= rewrite(&mut tree, message, me);
        }
        if changed {
            Outcome::changed(tree)
        } else {
            Outcome::pass()
        }
    }
}

/// Draws the tables of the message at `at` and of what it forwards. The text of the user's own
/// messages stays: the client would save the drawn table when one is edited.
fn rewrite(tree: &mut Tree, at: usize, me: u64) -> bool {
    let author = child(tree, at, "author").and_then(|a| id_of(tree, a, "id"));
    let mut changed = false;
    for part in with_forwards(tree, at) {
        if part == at && author.is_none_or(|a| a == me) {
            continue;
        }
        if let Some(content) = child(tree, part, "content")
            && let Some(new) = text(&tree.nodes[content]).and_then(table::render_tables)
        {
            set_text(tree, content, new);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::{from_json, to_json};
    use serde_json::json;

    const TABLE: &str = "|a|b|\n|---|---|\n|1|2|";
    const DRAWN: &str = "```\na │ b\n──┼──\n1 │ 2\n```";

    #[test]
    fn others_messages_change_and_own_ones_do_not() {
        let message = |author: &str| json!({"author": {"id": author}, "content": TABLE});
        let mut theirs = from_json(&message("5"));
        assert!(rewrite(&mut theirs, 0, 9));
        assert_eq!(to_json(&theirs)["content"], DRAWN);
        assert!(!rewrite(&mut from_json(&message("9")), 0, 9));
        // An update without an author could be the user's own.
        assert!(!rewrite(&mut from_json(&json!({"content": TABLE})), 0, 9));
    }

    #[test]
    fn forwards_change_even_in_an_own_message() {
        let mut m = from_json(&json!({
            "author": {"id": "9"}, "content": "",
            "message_snapshots": [{"message": {"content": TABLE}}]
        }));
        assert!(rewrite(&mut m, 0, 9));
        let m = to_json(&m);
        assert_eq!(m["message_snapshots"][0]["message"]["content"], DRAWN);
    }
}
