// SPDX-License-Identifier: GPL-3.0-or-later
//! Declutter for PhoeCord, after Equicord's `src/equicordplugins/declutter`:
//! Vencord, a Discord client mod
//! Copyright (c) 2026 Vendicated and contributors
//!
//! Only the parts that are data: avatar decorations, nameplates and server tags are taken out of
//! the users the client receives.

use common::{child, flag, from_json, id_of, items, text, to_json_at};
use phoecord::{Event, EventKind, Manifest, Node, Outcome, Plugin, Tree, host};
use serde_json::json;

/// How long after a start the lists are read, and how long until another try, in milliseconds.
const FIRST_MS: u64 = 1500;
const AGAIN_MS: u64 = 5000;
const TRIES: u32 = 6;

#[derive(Clone, Copy)]
struct Hide {
    decorations: bool,
    nameplates: bool,
    tags: bool,
}

struct Declutter {
    started: bool,
}

#[phoecord::plugin]
impl Plugin for Declutter {
    fn new() -> Self {
        Declutter { started: false }
    }

    fn manifest(&mut self) -> Manifest {
        phoecord::manifest(
            "declutter",
            "Declutter",
            "Hides avatar decorations, nameplates and server tags",
        )
    }

    /// `READY` names every friend and DM, but it can be several megabytes, and one that does not
    /// fit a package's 32 MB of memory would stop the plugin. So it is refused here, before it is
    /// copied in, and only starts [`refresh`].
    fn wants(&mut self, kind: &EventKind) -> bool {
        let ready = matches!(kind, EventKind::Dispatch(name) if name == "READY");
        if ready || !self.started {
            self.started = true;
            again(FIRST_MS, 1);
        }
        !ready
    }

    fn on_event(&mut self, event: Event) -> Outcome {
        let hide = Hide::read();
        let mut tree = match event {
            Event::Dispatch(d) if d.name == "PHOECORD_TIMER" => {
                let tag = child(&d.payload, 0, "d").and_then(|t| id_of(&d.payload, t, "tag"));
                refresh(hide, tag.unwrap_or(1) as u32);
                return Outcome::pass();
            }
            Event::Dispatch(d) => d.payload,
            Event::RestResponse(r) if own_profile(&r.route, host::self_id()) => {
                return Outcome::pass();
            }
            Event::RestResponse(r) => r.body,
            _ => return Outcome::pass(),
        };
        if hide.clean(&mut tree) {
            Outcome::changed(tree)
        } else {
            Outcome::pass()
        }
    }
}

impl Hide {
    /// The user's settings, with the defaults of the original.
    fn read() -> Hide {
        // Decor gives users decorations of its own; the original leaves them alone too.
        let decorations = flag("removeAvatarDecoration", false)
            && !matches!(host::plugin_enabled("decor"), Ok(Some(true)));
        Hide {
            decorations,
            nameplates: flag("removeNameplate", true),
            tags: flag("removeClanTag", true),
        }
    }

    fn hides(self, key: &str) -> bool {
        match key {
            "avatar_decoration_data" => self.decorations,
            "nameplate" => self.nameplates,
            // `clan` is the older name of the same thing; Discord sends both.
            "primary_guild" | "clan" => self.tags,
            _ => false,
        }
    }

    /// Empties the hidden fields wherever they are in `tree`; whether there were any.
    fn clean(self, tree: &mut Tree) -> bool {
        let found: Vec<usize> = tree
            .nodes
            .iter()
            .filter_map(|node| match node {
                Node::Map(pairs) => Some(pairs),
                _ => None,
            })
            .flatten()
            .filter(|(key, _)| text(&tree.nodes[*key as usize]).is_some_and(|k| self.hides(k)))
            .map(|&(_, value)| value as usize)
            .filter(|&value| !matches!(tree.nodes[value], Node::Null))
            .collect();
        for &value in &found {
            tree.nodes[value] = Node::Null;
        }
        !found.is_empty()
    }
}

/// The user's own profile keeps everything: the profile settings are filled from it.
fn own_profile(route: &str, me: Option<u64>) -> bool {
    let user = route
        .strip_prefix("/users/")
        .and_then(|r| r.strip_suffix("/profile"));
    user.is_some_and(|u| u == "@me" || me.is_some_and(|me| u == me.to_string()))
}

fn again(ms: u64, attempt: u32) {
    if let Err(e) = host::schedule(ms, &attempt.to_string()) {
        host::log(&e);
    }
}

/// Shows the people of the DM list and the friends list again without what is hidden: the client
/// has them from `READY`.
fn refresh(hide: Hide, attempt: u32) {
    if !(hide.decorations || hide.nameplates || hide.tags) {
        return;
    }
    // The user's own account is in neither list.
    match host::rest("GET", "/users/@me", None) {
        Ok(answer) if answer.status == 200 => {
            for frame in answer.body.iter().flat_map(|me| own_frames(hide, me)) {
                let _ = host::emit_dispatch(&frame);
            }
        }
        // Right after a start the client has not signed in with PhoeCord watching yet.
        _ if attempt < TRIES => return again(AGAIN_MS, attempt + 1),
        _ => return host::log("the user's own account could not be read"),
    }
    let mut shown = Vec::new();
    for route in ["/users/@me/channels", "/users/@me/relationships"] {
        let body = match host::rest("GET", route, None) {
            Ok(answer) if answer.status == 200 => answer.body,
            _ if attempt < TRIES => return again(AGAIN_MS, attempt + 1),
            _ => return host::log("the DM and friend lists could not be read"),
        };
        for (id, frame) in body.iter().flat_map(|b| frames(hide, b)) {
            if !shown.contains(&id) {
                shown.push(id);
                let _ = host::emit_dispatch(&frame);
            }
        }
    }
    host::log(&format!(
        "{} people of the DM and friend lists cleaned",
        shown.len()
    ));
}

/// The updates for the user's own account, when something is hidden there. The account panel goes
/// by `USER_UPDATE`, which leaves the tag next to the user's messages as it was (Phoenix
/// 2.0.102204); that one goes by `PRESENCE_UPDATE`. Only what the change needs: the client keeps the fields it is not told about, such as the Nitro level FakeNitro sets.
fn own_frames(hide: Hide, me: &Tree) -> Vec<Tree> {
    let mut user = to_json_at(me, 0);
    let Some(fields) = user.as_object_mut() else {
        return Vec::new();
    };
    fields.retain(|key, _| {
        matches!(
            key.as_str(),
            "id" | "username"
                | "global_name"
                | "discriminator"
                | "avatar"
                | "avatar_decoration_data"
                | "collectibles"
                | "primary_guild"
                | "clan"
        )
    });
    [
        ("USER_UPDATE", user.clone()),
        ("PRESENCE_UPDATE", json!({"user": user})),
    ]
    .into_iter()
    .filter_map(|(name, d)| {
        let mut frame = from_json(&json!({"op": 0, "t": name, "d": d}));
        hide.clean(&mut frame).then_some(frame)
    })
    .collect()
}

/// For each user in `list` that has something hidden: the id, and a `PRESENCE_UPDATE` with the
/// user and no status, which changes the client's copy of the user and leaves the status alone.
fn frames(hide: Hide, list: &Tree) -> Vec<(u64, Tree)> {
    let mut users = Vec::new();
    for entry in items(list, 0) {
        if let Some(recipients) = child(list, entry, "recipients") {
            users.extend(items(list, recipients));
        }
        users.extend(child(list, entry, "user"));
    }
    users
        .into_iter()
        .filter_map(|at| {
            let d = json!({"user": to_json_at(list, at)});
            let mut frame = from_json(&json!({"op": 0, "t": "PRESENCE_UPDATE", "d": d}));
            let id = id_of(list, at, "id")?;
            hide.clean(&mut frame).then_some((id, frame))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::to_json;
    use serde_json::Value;

    const ALL: Hide = Hide {
        decorations: true,
        nameplates: true,
        tags: true,
    };

    fn user(id: &str) -> Value {
        json!({
            "id": id, "username": "someone",
            "avatar_decoration_data": {"asset": "a_1", "sku_id": "2"},
            "collectibles": {"nameplate": {"asset": "x"}, "other": {"asset": "y"}},
            "primary_guild": {"tag": "ABC", "identity_enabled": true},
            "clan": {"tag": "ABC"}
        })
    }

    fn cleaned(hide: Hide, v: &Value) -> Value {
        let mut tree = from_json(v);
        hide.clean(&mut tree);
        to_json(&tree)
    }

    #[test]
    fn each_part_goes_by_its_own_setting() {
        let none = Hide {
            decorations: false,
            nameplates: false,
            tags: false,
        };
        let v = user("1");
        assert!(!none.clean(&mut from_json(&v)));

        let u = cleaned(
            Hide {
                decorations: true,
                ..none
            },
            &v,
        );
        assert!(u["avatar_decoration_data"].is_null());
        assert_eq!(
            (&u["collectibles"], &u["clan"]),
            (&v["collectibles"], &v["clan"])
        );

        let u = cleaned(
            Hide {
                nameplates: true,
                ..none
            },
            &v,
        );
        assert_eq!(
            u["collectibles"],
            json!({"nameplate": null, "other": {"asset": "y"}})
        );
        assert_eq!(u["primary_guild"], v["primary_guild"]);

        let u = cleaned(Hide { tags: true, ..none }, &v);
        assert!(u["primary_guild"].is_null() && u["clan"].is_null());
        assert_eq!(u["avatar_decoration_data"], v["avatar_decoration_data"]);
    }

    #[test]
    fn users_are_found_at_any_depth_and_the_rest_stays() {
        let v = json!({"op": 0, "d": {"ops": [{"items": [
            {"member": {"user": user("1"), "nick": "n", "avatar_decoration_data": {"asset": "z"}}}
        ]}]}});
        let out = cleaned(ALL, &v);
        let member = &out["d"]["ops"][0]["items"][0]["member"];
        assert!(member["avatar_decoration_data"].is_null() && member["user"]["clan"].is_null());
        assert_eq!(
            (&member["nick"], &member["user"]["username"]),
            (&json!("n"), &json!("someone"))
        );
        assert!(
            !ALL.clean(&mut from_json(&out)),
            "nothing is left to change"
        );
    }

    #[test]
    fn the_lists_become_updates_without_a_status() {
        let plain = json!({"id": "3", "username": "plain", "clan": null});
        let dms =
            from_json(&json!([{"recipients": [user("1"), plain]}, {"recipients": [user("2")]}]));
        let out = frames(ALL, &dms);
        assert_eq!(out.iter().map(|f| f.0).collect::<Vec<_>>(), [1, 2]);
        let frame = to_json(&out[0].1);
        assert_eq!(frame["t"], "PRESENCE_UPDATE");
        assert_eq!(frame["d"].as_object().unwrap().len(), 1);
        assert!(frame["d"]["user"]["primary_guild"].is_null());
        assert_eq!(
            frames(ALL, &from_json(&json!([{"user": user("4")}]))).len(),
            1
        );
    }

    #[test]
    fn the_own_update_says_only_what_it_must() {
        let mut me = user("7");
        me["email"] = json!("someone@example.com");
        me["premium_type"] = json!(0);
        let d = to_json(&own_frames(ALL, &from_json(&me))[0])["d"].clone();
        assert!(d.get("email").is_none() && d.get("premium_type").is_none());
        assert!(d["primary_guild"].is_null() && d["username"] == "someone");
        assert!(own_frames(ALL, &from_json(&json!({"id": "7", "clan": null}))).is_empty());
    }

    #[test]
    fn the_own_profile_is_left_alone() {
        assert!(own_profile("/users/@me/profile", None));
        assert!(own_profile("/users/7/profile", Some(7)));
        assert!(!own_profile("/users/8/profile", Some(7)));
        assert!(!own_profile("/channels/7/messages", Some(7)));
    }
}
