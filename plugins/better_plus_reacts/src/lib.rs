// SPDX-License-Identifier: GPL-3.0-or-later
//! BetterPlusReacts for PhoeCord, after Equicord's `src/equicordplugins/betterPlusReacts`:
//! Vencord, a Discord client mod
//! Copyright (c) 2024 Vendicated and contributors
//!
//! The original changes the client's own `+:emoji:`. A package cannot, so this one catches the
//! message on its way out: Discord never gets it, only the reaction.

use common::{child, from_json, id_of, items, messages_channel, text_of};
use phoecord::{Event, Manifest, Node, Outcome, Plugin, Tree, host};
use serde_json::{Value, json};

/// Discord gives at most this many messages at once.
const MOST: usize = 100;
/// The author of PhoeCord's own local messages. With the user's id the client could take this
/// bare author for the user's new profile.
const LOCAL_AUTHOR: &str = "1000000000000000001";
const EPHEMERAL: i64 = 1 << 6;
/// When the stand-in message is taken off, in milliseconds after the send. Twice, in case the
/// client was slow to add it.
const TAKE_OFF: [u64; 2] = [300, 2000];

struct BetterPlusReacts;

#[phoecord::plugin]
impl Plugin for BetterPlusReacts {
    fn new() -> Self {
        BetterPlusReacts
    }

    fn manifest(&mut self) -> Manifest {
        phoecord::manifest(
            "better_plus_reacts",
            "BetterPlusReacts",
            "The number of pluses before an emoji picks the message to react to",
        )
    }

    fn on_event(&mut self, event: Event) -> Outcome {
        match event {
            Event::RestRequest(r) => {
                let (Some(channel), Some(body)) = (messages_channel(&r.route), r.body) else {
                    return Outcome::pass();
                };
                match wanted(&body) {
                    Some(reaction) => react(channel, &reaction),
                    None => Outcome::pass(),
                }
            }
            Event::Dispatch(d) => {
                let tag = child(&d.payload, 0, "d").and_then(|d1| text_of(&d.payload, d1, "tag"));
                if let Some((channel, message)) = tag.and_then(|t| t.split_once(':')) {
                    take_off(channel, message);
                }
                Outcome::pass()
            }
            _ => Outcome::pass(),
        }
    }
}

#[derive(Debug, PartialEq)]
struct Reaction {
    /// 1 is the newest message.
    nth: usize,
    /// As it goes into the route.
    emoji: String,
    /// The client's id for the message it shows as being sent.
    nonce: u64,
}

/// The reaction a message stands for: only pluses and one emoji, with nothing attached.
fn wanted(body: &Tree) -> Option<Reaction> {
    let (nth, emoji) = parse(text_of(body, 0, "content")?)?;
    let empty = |key| match child(body, 0, key).map(|at| &body.nodes[at]) {
        None | Some(Node::Null) => true,
        Some(Node::List(l)) => l.is_empty(),
        Some(_) => false,
    };
    let alone = ["attachments", "sticker_ids", "embeds", "poll"]
        .into_iter()
        .all(empty);
    let nonce = id_of(body, 0, "nonce")?;
    alone.then_some(Reaction { nth, emoji, nonce })
}

/// `++` and an emoji as (2, the emoji as it goes into a route).
fn parse(content: &str) -> Option<(usize, String)> {
    let content = content.trim();
    let emoji = content.trim_start_matches('+');
    let nth = content.len() - emoji.len();
    if nth == 0 {
        return None;
    }
    let custom = emoji
        .strip_prefix("<a:")
        .or_else(|| emoji.strip_prefix("<:"))
        .and_then(|e| e.strip_suffix('>'));
    if let Some(custom) = custom {
        let (name, id) = custom.split_once(':')?;
        let name_ok =
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        id.parse::<u64>().ok()?;
        return name_ok.then(|| (nth, custom.to_string()));
    }
    emojis::get(emoji)?;
    let encoded = emoji.bytes().map(|b| format!("%{b:02X}")).collect();
    Some((nth, encoded))
}

fn react(channel: u64, r: &Reaction) -> Outcome {
    match add(channel, r) {
        Ok(()) => {
            host::log("reaction added");
            // The client waits for the message it sent. It gets one only the user could see,
            // which goes away at once.
            let message = r.nonce + 1;
            take_off(&channel.to_string(), &r.nonce.to_string());
            for ms in TAKE_OFF {
                let _ = host::schedule(ms, &format!("{channel}:{message}"));
            }
            Outcome::reply(200, Some(from_json(&stand_in(channel, message, r.nonce))))
        }
        Err(why) => {
            host::log(&format!("no reaction: {why}"));
            // The refusal Discord gives a bad message: the client marks it as failed and does
            // not try again.
            let body = json!({"code": 50035, "message": format!("BetterPlusReacts: {why}")});
            Outcome::reply(400, Some(from_json(&body)))
        }
    }
}

/// Adds the reaction as the user.
fn add(channel: u64, r: &Reaction) -> Result<(), String> {
    if r.nth > MOST {
        return Err(format!("it reaches back {MOST} messages at most"));
    }
    let route = format!("/channels/{channel}/messages?limit={}", r.nth);
    let page = host::rest("GET", &route, None)?;
    if page.status != 200 {
        return Err(format!("Discord gave no messages (HTTP {})", page.status));
    }
    // Newest first.
    let message = page
        .body
        .and_then(|b| id_of(&b, *items(&b, 0).get(r.nth - 1)?, "id"))
        .ok_or("there are not that many messages")?;
    let route = format!(
        "/channels/{channel}/messages/{message}/reactions/{}/@me",
        r.emoji
    );
    let answer = host::rest("PUT", &route, None)?;
    if (200..300).contains(&answer.status) {
        Ok(())
    } else {
        Err(format!(
            "Discord refused the reaction (HTTP {})",
            answer.status
        ))
    }
}

/// Takes a message off the user's own screen.
fn take_off(channel: &str, message: &str) {
    let frame = json!({
        "op": 0, "t": "MESSAGE_DELETE", "d": {"id": message, "channel_id": channel}
    });
    if let Err(e) = host::emit_dispatch(&from_json(&frame)) {
        host::log(&e);
    }
}

fn stand_in(channel: u64, id: u64, nonce: u64) -> Value {
    json!({
        "id": id.to_string(),
        "channel_id": channel.to_string(),
        "nonce": nonce.to_string(),
        "type": 0,
        "content": "Reaction added",
        "flags": EPHEMERAL,
        "tts": false,
        "pinned": false,
        "mention_everyone": false,
        "mentions": [], "mention_roles": [], "attachments": [], "embeds": [], "components": [],
        "timestamp": timestamp(id),
        "edited_timestamp": null,
        "author": {
            "id": LOCAL_AUTHOR, "username": "PhoeCord", "discriminator": "0000",
            "avatar": null, "bot": true
        }
    })
}

/// When a Discord id was made, as Discord writes times.
fn timestamp(id: u64) -> String {
    let secs = ((id >> 22) + 1_420_070_400_000) / 1000;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Days to a date: Howard Hinnant's `civil_from_days`, for dates after 1970.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000000+00:00",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluses_and_one_emoji() {
        let thumb = "%F0%9F%91%8D".to_string();
        assert_eq!(parse("+👍"), Some((1, thumb.clone())));
        assert_eq!(parse(" +++👍 "), Some((3, thumb)));
        assert_eq!(parse("++<:blob:123>"), Some((2, "blob:123".into())));
        assert_eq!(parse("++<a:blob:123>"), Some((2, "blob:123".into())));
        assert_eq!(parse("++❤️").unwrap().1, "%E2%9D%A4%EF%B8%8F");
        assert!(parse("++👍🏽").is_some() && parse("++🇮🇳").is_some());
    }

    #[test]
    fn other_messages_go_out() {
        for text in [
            "👍",
            "++",
            "+1",
            "+ 👍",
            "++👍👍",
            "++👍 yes",
            "C++",
            "++:shrug:",
            "++<@123>",
            "++<:blob:x>",
            "++<:a/b:1>",
            "",
            "+<:blob:123><:blob:123>",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn only_a_bare_message_counts() {
        let body = |extra: Value| {
            let mut b = json!({"content": "++👍", "nonce": "77", "sticker_ids": []});
            b.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            wanted(&from_json(&b))
        };
        let r = body(json!({"tts": false, "message_reference": {"message_id": "1"}})).unwrap();
        assert_eq!((r.nth, r.nonce), (2, 77));
        assert_eq!(body(json!({"attachments": [{"id": "0"}]})), None);
        assert_eq!(body(json!({"sticker_ids": ["1"]})), None);
        assert_eq!(body(json!({"poll": {"question": {}}})), None);
        assert_eq!(body(json!({"nonce": null})), None);
    }

    #[test]
    fn times_come_from_the_id() {
        // The example of Discord's API documentation.
        assert_eq!(
            timestamp(175928847299117063),
            "2016-04-30T11:18:25.000000+00:00"
        );
        assert_eq!(timestamp(0), "2015-01-01T00:00:00.000000+00:00");
    }
}
