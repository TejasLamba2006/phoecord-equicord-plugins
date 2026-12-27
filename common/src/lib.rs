// SPDX-License-Identifier: GPL-3.0-or-later
//! Payload helpers shared by the plugins.
//!
//! An event's payload is a `Tree`: a flat list of nodes that name their children by index, with
//! the root at 0. The host refuses a tree that uses a node twice, but ignores unused ones, so a
//! value is replaced by overwriting its node or by adding a node at the end.

use phoecord::{Node, Tree, host};
use serde_json::Value;

/// The text of a string in either gateway encoding (JSON or ETF).
pub fn text(node: &Node) -> Option<&str> {
    match node {
        Node::String(s) | Node::Atom(s) => Some(s),
        Node::Bin(b) | Node::Charlist(b) => std::str::from_utf8(b).ok(),
        _ => None,
    }
}

/// The node under `key` of the map at `at`.
pub fn child(tree: &Tree, at: usize, key: &str) -> Option<usize> {
    let Node::Map(pairs) = tree.nodes.get(at)? else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| tree.nodes.get(*k as usize).and_then(text) == Some(key))
        .map(|(_, v)| *v as usize)
}

/// The nodes of the list at `at`; empty when it is no list.
pub fn items(tree: &Tree, at: usize) -> Vec<usize> {
    match tree.nodes.get(at) {
        Some(Node::List(ids)) => ids.iter().map(|&i| i as usize).collect(),
        _ => Vec::new(),
    }
}

/// The text under `key` of the map at `at`.
pub fn text_of<'a>(tree: &'a Tree, at: usize, key: &str) -> Option<&'a str> {
    text(&tree.nodes[child(tree, at, key)?])
}

/// The integer under `key` of the map at `at`.
pub fn int_of(tree: &Tree, at: usize, key: &str) -> Option<i64> {
    match tree.nodes[child(tree, at, key)?] {
        Node::Int(n) => Some(n),
        _ => None,
    }
}

/// The Discord id under `key` of the map at `at`: a string in JSON, a number in ETF.
pub fn id_of(tree: &Tree, at: usize, key: &str) -> Option<u64> {
    match &tree.nodes[child(tree, at, key)?] {
        Node::Int(n) => u64::try_from(*n).ok(),
        Node::Big((0, low)) => Some(*low),
        node => text(node)?.parse().ok(),
    }
}

/// Replaces the text of the node at `at`, in the encoding it came in.
pub fn set_text(tree: &mut Tree, at: usize, new: String) {
    let node = &mut tree.nodes[at];
    *node = match node {
        Node::Bin(_) => Node::Bin(new.into_bytes()),
        _ => Node::String(new),
    };
}

/// The message at `at` and the messages it forwards.
pub fn with_forwards(tree: &Tree, at: usize) -> Vec<usize> {
    let forwards = child(tree, at, "message_snapshots")
        .map(|list| items(tree, list))
        .unwrap_or_default();
    std::iter::once(at)
        .chain(
            forwards
                .into_iter()
                .filter_map(|f| child(tree, f, "message")),
        )
        .collect()
}

/// The channel of `/channels/{id}/messages`.
pub fn messages_channel(route: &str) -> Option<u64> {
    route
        .strip_prefix("/channels/")?
        .strip_suffix("/messages")?
        .parse()
        .ok()
}

/// A switch from the user's settings.
pub fn flag(key: &str, default: bool) -> bool {
    match host::setting(key).as_ref().and_then(|t| t.nodes.first()) {
        Some(Node::Bool(on)) => *on,
        _ => default,
    }
}

/// `value` as a payload.
pub fn from_json(value: &Value) -> Tree {
    fn push(nodes: &mut Vec<Node>, value: &Value) -> u32 {
        let at = nodes.len();
        nodes.push(Node::Null);
        nodes[at] = match value {
            Value::Null => Node::Null,
            Value::Bool(b) => Node::Bool(*b),
            Value::Number(n) => n
                .as_i64()
                .map_or_else(|| Node::Float(n.as_f64().unwrap_or(0.0)), Node::Int),
            Value::String(s) => Node::String(s.clone()),
            Value::Array(list) => Node::List(list.iter().map(|v| push(nodes, v)).collect()),
            Value::Object(map) => Node::Map(
                map.iter()
                    .map(|(k, v)| {
                        let key = nodes.len() as u32;
                        nodes.push(Node::String(k.clone()));
                        (key, push(nodes, v))
                    })
                    .collect(),
            ),
        };
        at as u32
    }
    let mut nodes = Vec::new();
    push(&mut nodes, value);
    Tree { nodes }
}

/// The payload as JSON.
pub fn to_json(tree: &Tree) -> Value {
    to_json_at(tree, 0)
}

/// The part of the payload at `at` as JSON.
pub fn to_json_at(tree: &Tree, at: usize) -> Value {
    match &tree.nodes[at] {
        Node::Null => Value::Null,
        Node::Bool(b) => (*b).into(),
        Node::Int(n) => (*n).into(),
        Node::Big((_, low)) => (*low).into(),
        Node::Float(f) => (*f).into(),
        Node::List(ids) | Node::Tuple(ids) => {
            ids.iter().map(|&i| to_json_at(tree, i as usize)).collect()
        }
        Node::Map(pairs) => Value::Object(
            pairs
                .iter()
                .map(|&(k, v)| {
                    let key = text(&tree.nodes[k as usize]).unwrap_or_default();
                    (key.to_string(), to_json_at(tree, v as usize))
                })
                .collect(),
        ),
        node => text(node).unwrap_or_default().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_survives_the_round_trip() {
        let v = json!({"a": [1, null, {"b": "c"}], "d": true, "e": 1.5});
        assert_eq!(to_json(&from_json(&v)), v);
    }

    #[test]
    fn etf_text_keeps_its_encoding() {
        let mut t = Tree {
            nodes: vec![
                Node::Map(vec![(1, 2), (3, 4)]),
                Node::Atom("content".into()),
                Node::Bin(b"old".to_vec()),
                Node::Atom("id".into()),
                Node::Int(7),
            ],
        };
        assert_eq!(text_of(&t, 0, "content"), Some("old"));
        assert_eq!(id_of(&t, 0, "id"), Some(7));
        set_text(&mut t, 2, "new".into());
        assert!(matches!(&t.nodes[2], Node::Bin(b) if b == b"new"));
    }

    #[test]
    fn only_a_channels_message_list_matches() {
        assert_eq!(messages_channel("/channels/12/messages"), Some(12));
        for other in [
            "/channels/12/messages/3",
            "/channels/12/threads/3/messages",
            "/channels/preload-messages",
            "/guilds/12/messages",
        ] {
            assert_eq!(messages_channel(other), None, "{other}");
        }
    }
}
