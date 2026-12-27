// SPDX-License-Identifier: GPL-3.0-or-later
//! Loads the packages of `dist/` (run `scripts/package.sh` first) the way PhoeCord does and feeds
//! them made-up traffic. Nothing here touches the network.

use phoecord_core::plugin::HostResponse;
use phoecord_core::{ChainHost, Host, Val};
use phoecord_plugin_runtime::package::PackageSet;
use phoecord_plugin_runtime::wasm::WasmRuntime;
use phoecord_plugin_runtime::{Chain, Outcome};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

const ME: u64 = 900;

/// A host with canned answers from Discord.
#[derive(Default)]
struct Fake {
    settings: HashMap<String, Value>,
    answers: HashMap<String, (u16, Value)>,
    calls: Vec<String>,
    dispatched: Vec<Value>,
    scheduled: Vec<(u64, String)>,
    logs: Vec<String>,
    decor: bool,
}

impl Fake {
    fn set(mut self, key: &str, value: Value) -> Fake {
        self.settings.insert(key.into(), value);
        self
    }
    fn answer(mut self, call: &str, status: u16, body: Value) -> Fake {
        self.answers.insert(call.into(), (status, body));
        self
    }
}

impl Host for Fake {
    fn setting(&self, key: &str) -> Option<Val> {
        self.settings.get(key).cloned().map(Val::from_json)
    }
    fn kv_get(&self, _: &str) -> Option<Val> {
        None
    }
    fn kv_set(&mut self, _: &str, _: Val) {}
    fn self_id(&self) -> Option<u64> {
        Some(ME)
    }
    fn notify(&mut self, _: &str, _: &str) {}
    fn log(&mut self, message: &str) {
        self.logs.push(message.into());
    }
    fn emit_send(&mut self, _: i64, _: Val) {}
    fn guild_emojis(&self, _: u64) -> Vec<u64> {
        Vec::new()
    }
    fn channel_guild(&self, _: u64) -> Option<u64> {
        None
    }
    fn rest(&mut self, method: &str, route: &str, _: Option<&Val>) -> Result<HostResponse, String> {
        let call = format!("{method} {route}");
        self.calls.push(call.clone());
        let (status, body) = self.answers.get(&call).ok_or("client not signed in yet")?;
        let mut answer = HostResponse::new(*status);
        answer.body = Some(Val::from_json(body.clone()));
        Ok(answer)
    }
    fn emit_dispatch(&mut self, payload: Val) {
        self.dispatched.push(payload.to_json());
    }
    fn plugin_enabled(&self, id: &str) -> Option<bool> {
        Some(id == "decor" && self.decor)
    }
    fn schedule(&mut self, after_ms: u64, tag: &str) -> Result<(), String> {
        self.scheduled.push((after_ms, tag.into()));
        Ok(())
    }
}

impl ChainHost for Fake {}

/// One plugin of `dist/` in a chain of its own.
struct Loaded {
    chain: Chain,
    id: &'static str,
    host: Fake,
    _set: PackageSet,
    root: std::path::PathBuf,
}

impl Drop for Loaded {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn load(id: &'static str, test: &str, host: Fake) -> Loaded {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../dist")
        .join(id);
    let root = std::env::temp_dir().join(format!("phx-{}-{id}-{test}", std::process::id()));
    let to = root.join(id);
    std::fs::create_dir_all(to.join("i18n")).unwrap();
    for file in ["plugin.toml", "plugin.wasm", "i18n/en.ftl"] {
        let copied = std::fs::copy(from.join(file), to.join(file));
        assert!(
            copied.is_ok() || file.starts_with("i18n"),
            "{id}: run scripts/package.sh"
        );
    }
    let chain = Chain::default();
    let mut set = PackageSet::new(WasmRuntime::new().unwrap(), root.clone());
    let logs = set.sync(&chain);
    assert_eq!(chain.ids(), [id], "{logs:?}");
    Loaded {
        chain,
        id,
        host,
        _set: set,
        root,
    }
}

impl Loaded {
    fn dispatch(&mut self, name: &str, d: Value) -> Option<Value> {
        let mut frame = Val::from_json(json!({"op": 0, "t": name, "s": 1, "d": d}));
        let out = self
            .chain
            .dispatch(&mut self.host, name, &mut frame, &mut Vec::new());
        self.result(out, frame).map(|f| f["d"].clone())
    }

    fn response(&mut self, method: &str, route: &str, body: Value) -> Option<Value> {
        let mut body = Val::from_json(body);
        let out = self
            .chain
            .rest_response(&mut self.host, method, route, 200, &mut body);
        self.result(out, body)
    }

    fn result(&self, out: Outcome, payload: Val) -> Option<Value> {
        self.runs();
        match out {
            Outcome::Changed => Some(payload.to_json()),
            Outcome::Untouched => None,
            other => panic!("{other:?}"),
        }
    }

    fn runs(&self) {
        let stopped = self.chain.stopped(self.id);
        assert!(stopped.is_none(), "{stopped:?} {:?}", self.host.logs);
    }

    fn timer(&mut self) {
        let (_, tag) = self.host.scheduled.remove(0);
        assert_eq!(self.dispatch("PHOECORD_TIMER", json!({"tag": tag})), None);
    }
}

#[test]
fn markdown_tables_live_and_in_history() {
    let mut p = load("markdown_tables", "all", Fake::default());
    let table = "|a|b|\n|---|---|\n|1|2|";
    let drawn = "```\na │ b\n──┼──\n1 │ 2\n```";
    let message =
        |author: &str, text: &str| json!({"id": "1", "author": {"id": author}, "content": text});

    for name in ["MESSAGE_CREATE", "MESSAGE_UPDATE"] {
        let d = p.dispatch(name, message("5", table)).unwrap();
        assert_eq!(d, message("5", drawn));
        assert_eq!(
            p.dispatch(name, message("900", table)),
            None,
            "an own message"
        );
        assert_eq!(p.dispatch(name, message("5", "hi | there")), None);
    }
    assert_eq!(
        p.dispatch("MESSAGE_UPDATE", json!({"id": "1", "embeds": []})),
        None
    );

    let page = json!([
        message("5", table),
        message("900", table),
        message("6", "x")
    ]);
    let page = p.response("GET", "/channels/3/messages", page).unwrap();
    assert_eq!(
        page,
        json!([
            message("5", drawn),
            message("900", table),
            message("6", "x")
        ])
    );
}

const SEND: &str = "/channels/3/messages";
const PAGE: &str = "GET /channels/3/messages?limit=2";
const PUT: &str = "PUT /channels/3/messages/11/reactions/%F0%9F%91%8D/@me";
/// 2026-12-27, as the client makes them.
const NONCE: u64 = 1_454_000_000_000_000_000;

fn send(p: &mut Loaded, content: &str) -> Outcome {
    let mut body =
        Val::from_json(json!({"content": content, "nonce": NONCE.to_string(), "tts": false}));
    let out = p
        .chain
        .rest_request(&mut p.host, "POST", SEND, Some(&mut body));
    p.runs();
    out
}

#[test]
fn plus_reacts_reacts_and_cleans_up() {
    let host = Fake::default()
        .answer(PAGE, 200, json!([{"id": "12"}, {"id": "11"}]))
        .answer(PUT, 204, Value::Null);
    let mut p = load("better_plus_reacts", "ok", host);
    let Outcome::Replied { status, body, .. } = send(&mut p, "++👍") else {
        panic!("the message went out");
    };
    assert_eq!(p.host.calls, [PAGE, PUT]);
    let body = body.unwrap().to_json();
    let stand_in = (NONCE + 1).to_string();
    assert_eq!(
        (status, &body["id"], &body["nonce"]),
        (200, &json!(stand_in), &json!(NONCE.to_string()))
    );

    // The client's pending copy goes at once, the stand-in a moment later.
    let gone =
        |id: &str| json!({"op": 0, "t": "MESSAGE_DELETE", "d": {"id": id, "channel_id": "3"}});
    assert_eq!(p.host.dispatched, [gone(&NONCE.to_string())]);
    p.timer();
    p.timer();
    assert_eq!(p.host.dispatched[1..], [gone(&stand_in), gone(&stand_in)]);
}

#[test]
fn plus_reacts_never_sends_the_text_when_it_fails() {
    for host in [
        Fake::default(),
        Fake::default().answer(PAGE, 200, json!([{"id": "12"}])),
        Fake::default().answer(PAGE, 401, json!({})),
        Fake::default()
            .answer(PAGE, 200, json!([{"id": "12"}, {"id": "11"}]))
            .answer(PUT, 429, json!({"retry_after": 1})),
    ] {
        let mut p = load("better_plus_reacts", "fail", host);
        let out = send(&mut p, "++👍");
        assert!(
            matches!(out, Outcome::Replied { status: 400, .. }),
            "{out:?}"
        );
        assert!(p.host.dispatched.is_empty() && p.host.scheduled.is_empty());
    }
}

#[test]
fn plus_reacts_leaves_other_messages_alone() {
    let mut p = load("better_plus_reacts", "other", Fake::default());
    for text in ["hello", "+1", "C++", "++", "👍", "++👍 nice"] {
        assert_eq!(send(&mut p, text), Outcome::Untouched, "{text}");
    }
    assert!(p.host.calls.is_empty());
}

fn picture(name: &str) -> Value {
    json!({"id": "7", "channel_id": "3", "attachments": [{"filename": name, "content_type": "image/png"}]})
}

#[test]
fn blur_covers_nsfw_channels_and_asks_once() {
    let host = Fake::default()
        .answer(
            "GET /channels/3",
            200,
            json!({"id": "3", "type": 0, "nsfw": true, "parent_id": "2"}),
        )
        .answer(
            "GET /channels/4",
            200,
            json!({"id": "4", "type": 0, "nsfw": false}),
        )
        .answer(
            "GET /channels/5",
            200,
            json!({"id": "5", "type": 11, "parent_id": "3"}),
        );
    let mut p = load("blur_nsfw", "nsfw", host);
    let covered = picture("SPOILER_a.png");

    // Nothing is asked for a channel that was never opened.
    assert_eq!(p.dispatch("MESSAGE_CREATE", picture("a.png")), None);
    assert!(p.host.calls.is_empty());
    for _ in 0..2 {
        let page = p.response("GET", "/channels/3/messages", json!([picture("a.png")]));
        assert_eq!(page, Some(json!([covered])));
    }
    assert_eq!(
        p.dispatch("MESSAGE_CREATE", picture("a.png")),
        Some(covered.clone())
    );
    assert_eq!(p.dispatch("MESSAGE_CREATE", covered.clone()), None);
    assert_eq!(p.host.calls, ["GET /channels/3"]);

    assert_eq!(
        p.response("GET", "/channels/4/messages", json!([picture("a.png")])),
        None
    );
    // A thread goes by its channel.
    let thread = p.response("GET", "/channels/5/messages", json!([picture("a.png")]));
    assert_eq!(thread, Some(json!([covered])));
    // One that cannot be read is covered.
    let unknown = p.response("GET", "/channels/6/messages", json!([picture("a.png")]));
    assert_eq!(unknown, Some(json!([covered])));

    // The channel's switch was turned off.
    p.dispatch(
        "CHANNEL_UPDATE",
        json!({"id": "3", "type": 0, "nsfw": false}),
    );
    assert_eq!(p.dispatch("MESSAGE_CREATE", picture("a.png")), None);
}

#[test]
fn blur_settings() {
    let all = || Fake::default().set("blurAllChannels", json!(true));
    let mut p = load("blur_nsfw", "all", all());
    assert!(p.dispatch("MESSAGE_CREATE", picture("a.png")).is_some());
    assert!(p.host.calls.is_empty());

    let mut p = load(
        "blur_nsfw",
        "ignored",
        all().set("ignoredChannels", json!("9, 3")),
    );
    assert_eq!(p.dispatch("MESSAGE_CREATE", picture("a.png")), None);

    let host = all().set("ignoredChannels", json!("2")).answer(
        "GET /channels/3",
        200,
        json!({"id": "3", "type": 0, "parent_id": "2"}),
    );
    let mut p = load("blur_nsfw", "category", host);
    assert_eq!(
        p.response("GET", "/channels/3/messages", json!([picture("a.png")])),
        None
    );
}

fn user(id: &str) -> Value {
    json!({"id": id, "username": "someone", "avatar_decoration_data": {"asset": "a"},
           "collectibles": {"nameplate": {"asset": "n"}}, "primary_guild": {"tag": "ABC"}, "clan": {"tag": "ABC"}})
}

fn plain(id: &str) -> Value {
    json!({"id": id, "username": "someone", "avatar_decoration_data": {"asset": "a"},
           "collectibles": {"nameplate": null}, "primary_guild": null, "clan": null})
}

#[test]
fn declutter_cleans_users_and_keeps_out_of_the_own_profile() {
    let mut p = load("declutter", "users", Fake::default());
    let d = p
        .dispatch("MESSAGE_CREATE", json!({"author": user("5")}))
        .unwrap();
    assert_eq!(d["author"], plain("5"), "decorations stay by default");
    assert!(
        p.response("GET", "/users/5/profile", json!({"user": user("5")}))
            .is_some()
    );
    assert!(
        p.response("GET", "/users/900/profile", json!({"user": user("900")}))
            .is_none()
    );

    let decorations = || Fake::default().set("removeAvatarDecoration", json!(true));
    let mut p = load("declutter", "decorations", decorations());
    let d = p
        .dispatch("MESSAGE_CREATE", json!({"author": user("5")}))
        .unwrap();
    assert!(d["author"]["avatar_decoration_data"].is_null());
    let mut p = load(
        "declutter",
        "decor",
        Fake {
            decor: true,
            ..decorations()
        },
    );
    let d = p
        .dispatch("MESSAGE_CREATE", json!({"author": user("5")}))
        .unwrap();
    assert!(
        !d["author"]["avatar_decoration_data"].is_null(),
        "Decor is on"
    );
}

/// A `READY` of several megabytes would not fit the plugin's memory: it must not stop it, and the
/// lists it brings are cleaned after it.
#[test]
fn declutter_survives_a_big_ready_and_cleans_its_lists() {
    let mut p = load("declutter", "ready", Fake::default());
    let users: Vec<Value> = (0..20_000).map(|i| user(&i.to_string())).collect();
    assert_eq!(p.dispatch("READY", json!({"users": users})), None);
    assert_eq!(p.host.scheduled.len(), 1);

    p.timer();
    assert_eq!(p.host.scheduled.len(), 1, "not signed in: again later");
    assert!(p.host.dispatched.is_empty());

    let dms = json!([{"id": "1", "type": 1, "recipients": [user("5")]}]);
    let friends = json!([{"id": "5", "type": 1, "user": user("5")}, {"id": "6", "type": 1, "user": user("6")}]);
    p.host = std::mem::take(&mut p.host)
        .answer("GET /users/@me", 200, user("900"))
        .answer("GET /users/@me/channels", 200, dms)
        .answer("GET /users/@me/relationships", 200, friends);
    p.timer();
    let update = |name: &str, d: Value| json!({"op": 0, "t": name, "d": d});
    assert_eq!(
        p.host.dispatched,
        [
            update("USER_UPDATE", plain("900")),
            update("PRESENCE_UPDATE", json!({"user": plain("900")})),
            update("PRESENCE_UPDATE", json!({"user": plain("5")})),
            update("PRESENCE_UPDATE", json!({"user": plain("6")})),
        ]
    );
    assert!(p.host.scheduled.is_empty());
}
