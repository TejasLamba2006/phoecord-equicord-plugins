// SPDX-License-Identifier: GPL-3.0-or-later
//! BlurNSFW for PhoeCord, after Equicord's `src/plugins/blurNsfw`:
//! Vencord, a Discord client mod
//! Copyright (c) 2025 Vendicated and contributors
//!
//! The original blurs with CSS. Here pictures and videos are marked as spoilers on their way to the
//! client, which then covers them itself. Phoenix 2.0.102204 goes by the file name alone: the
//! `IS_SPOILER` attachment flag covers nothing there.

use common::{
    child, flag, id_of, int_of, items, messages_channel, set_text, text, text_of, with_forwards,
};
use phoecord::{Event, Manifest, Node, Outcome, Plugin, Tree, host};
use std::collections::HashMap;

/// The start of a spoiler's file name.
const SPOILER: &str = "SPOILER_";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Channel {
    nsfw: bool,
    parent: Option<u64>,
}

struct BlurNsfw {
    /// The channels Discord was asked about.
    channels: HashMap<u64, Channel>,
}

#[phoecord::plugin]
impl Plugin for BlurNsfw {
    fn new() -> Self {
        BlurNsfw {
            channels: HashMap::new(),
        }
    }

    fn manifest(&mut self) -> Manifest {
        phoecord::manifest(
            "blur_nsfw",
            "BlurNSFW",
            "Covers pictures and videos in NSFW channels until you click them",
        )
    }

    fn on_event(&mut self, event: Event) -> Outcome {
        let (mut tree, messages, channel, loaded) = match event {
            Event::Dispatch(d) => {
                let Some(data) = child(&d.payload, 0, "d") else {
                    return Outcome::pass();
                };
                if d.name == "CHANNEL_UPDATE" {
                    self.updated(&d.payload, data);
                    return Outcome::pass();
                }
                let channel = id_of(&d.payload, data, "channel_id");
                (d.payload, vec![data], channel, false)
            }
            Event::RestResponse(r) => {
                let messages = items(&r.body, 0);
                (r.body, messages, messages_channel(&r.route), true)
            }
            _ => return Outcome::pass(),
        };
        let Some(channel) = channel else {
            return Outcome::pass();
        };
        let names = uncovered(&tree, &messages);
        if names.is_empty() || !self.covers(channel, loaded) {
            return Outcome::pass();
        }
        for at in names {
            let name = text(&tree.nodes[at]).unwrap_or_default();
            let name = format!("{SPOILER}{name}");
            set_text(&mut tree, at, name);
        }
        Outcome::changed(tree)
    }
}

impl BlurNsfw {
    /// Whether pictures in `channel` are covered. Discord is asked about a channel only when
    /// the client loads its messages (`loaded`): one that was never opened shows nothing yet.
    fn covers(&mut self, channel: u64, loaded: bool) -> bool {
        let all = flag("blurAllChannels", false);
        let ignored = ids(host::setting("ignoredChannels")
            .as_ref()
            .and_then(|t| text(t.nodes.first()?))
            .unwrap_or_default());
        if let Some(known) = decide(all, &ignored, channel, None) {
            return known;
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.channels.entry(channel) {
            if !loaded {
                return all;
            }
            match look_up(channel) {
                Ok(found) => {
                    e.insert(found);
                }
                Err(why) => {
                    // Covered is the safe side, and the next load asks again.
                    host::log(&format!("covering a channel that could not be read: {why}"));
                    return true;
                }
            }
        }
        let info = self.channels.get(&channel).copied();
        decide(all, &ignored, channel, info).unwrap_or(all)
    }

    /// Keeps a known channel's NSFW switch and category up to date.
    fn updated(&mut self, tree: &Tree, data: usize) {
        if let Some(known) = id_of(tree, data, "id").and_then(|id| self.channels.get_mut(&id)) {
            *known = read(tree, data);
        }
    }
}

/// The rule of the original (`shouldBlur`); `None` when it takes `info` to tell.
fn decide(all: bool, ignored: &[u64], channel: u64, info: Option<Channel>) -> Option<bool> {
    if ignored.contains(&channel) {
        return Some(false);
    }
    if all && ignored.is_empty() {
        return Some(true);
    }
    let info = info?;
    let parent_ignored = info.parent.is_some_and(|p| ignored.contains(&p));
    Some((all || info.nsfw) && !parent_ignored)
}

/// The channel ids of the setting, split at anything that is no digit.
fn ids(setting: &str) -> Vec<u64> {
    setting
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|id| id.parse().ok())
        .collect()
}

fn read(tree: &Tree, at: usize) -> Channel {
    let nsfw = child(tree, at, "nsfw").map(|n| &tree.nodes[n]);
    Channel {
        nsfw: matches!(nsfw, Some(Node::Bool(true))),
        parent: id_of(tree, at, "parent_id"),
    }
}

fn get(channel: u64) -> Result<Tree, String> {
    let answer = host::rest("GET", &format!("/channels/{channel}"), None)?;
    match answer.body {
        Some(body) if answer.status == 200 => Ok(body),
        _ => Err(format!("HTTP {}", answer.status)),
    }
}

/// Asks Discord about a channel. A thread is as NSFW as the channel it is in.
fn look_up(channel: u64) -> Result<Channel, String> {
    let body = get(channel)?;
    let mut found = read(&body, 0);
    let thread = matches!(int_of(&body, 0, "type"), Some(10..=12));
    if let (true, Some(parent)) = (thread, found.parent) {
        found.nsfw = read(&get(parent)?, 0).nsfw;
    }
    Ok(found)
}

/// The file names of the pictures and videos in `messages`, and in what they forward, that are
/// no spoilers yet.
fn uncovered(tree: &Tree, messages: &[usize]) -> Vec<usize> {
    messages
        .iter()
        .flat_map(|&m| with_forwards(tree, m))
        .filter_map(|m| child(tree, m, "attachments"))
        .flat_map(|list| items(tree, list))
        .filter(|&a| {
            let kind = text_of(tree, a, "content_type").unwrap_or_default();
            kind.starts_with("image/")
                || kind.starts_with("video/")
                || int_of(tree, a, "width").is_some()
        })
        .filter_map(|a| child(tree, a, "filename"))
        .filter(|&n| text(&tree.nodes[n]).is_some_and(|name| !name.starts_with(SPOILER)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::from_json;
    use serde_json::json;

    fn info(nsfw: bool, parent: u64) -> Option<Channel> {
        let parent = Some(parent);
        Some(Channel { nsfw, parent })
    }

    #[test]
    fn nsfw_channels_are_covered() {
        assert_eq!(decide(false, &[], 1, None), None);
        assert_eq!(decide(false, &[], 1, info(true, 2)), Some(true));
        assert_eq!(decide(false, &[], 1, info(false, 2)), Some(false));
    }

    #[test]
    fn all_channels_and_exceptions() {
        assert_eq!(decide(true, &[], 1, None), Some(true));
        assert_eq!(decide(true, &[1], 1, None), Some(false));
        assert_eq!(decide(true, &[2], 1, info(false, 2)), Some(false));
        assert_eq!(decide(true, &[3], 1, info(false, 2)), Some(true));
        assert_eq!(decide(false, &[2], 1, info(true, 2)), Some(false));
    }

    #[test]
    fn the_list_takes_spaces_and_commas() {
        assert_eq!(ids("12, 34 56\n78,"), [12, 34, 56, 78]);
        assert!(ids("").is_empty());
    }

    #[test]
    fn finds_pictures_in_messages_and_forwards() {
        let file = |name: &str, kind: &str| json!({"filename": name, "content_type": kind});
        let t = from_json(&json!([
            {"attachments": [file("a.png", "image/png"), file("SPOILER_b.png", "image/png"),
                             file("c.ogg", "audio/ogg"), {"filename": "d", "width": 5}]},
            {"content": "none"},
            {"attachments": [], "message_snapshots": [
                {"message": {"attachments": [file("e.mp4", "video/mp4")]}}]}
        ]));
        let found = uncovered(&t, &items(&t, 0));
        let names: Vec<_> = found.iter().filter_map(|&n| text(&t.nodes[n])).collect();
        assert_eq!(names, ["a.png", "d", "e.mp4"]);
    }
}
