# Equicord plugins for PhoeCord

Four plugins from [Equicord](https://github.com/Equicord/Equicord), ported to [PhoeCord](https://github.com/Nanda070/phoecord), the mod loader for Discord Phoenix (Discord's native client).

| Plugin | What it does | Original by |
|:---|:---|:---|
| MarkdownTables | Shows Markdown tables in other people's messages as aligned columns | yafyx |
| BetterPlusReacts | `++:emoji:` reacts to the second-newest message, `+++:emoji:` to the third, and so on | Joona |
| BlurNSFW | Covers pictures and videos in NSFW channels until you click them | Ven |
| Declutter | Hides nameplates, server tags and avatar decorations | Leon135, prism, Kyuuhachi, SomeAspy |

They were tested with PhoeCord 1.6.5 on Linux and Phoenix 2.0.102204. Older versions may work but nobody has tried them.

PhoeCord does not let an add-on plugin draw anything or patch the client. These ports change the data on its way to or from Discord instead, so some things work differently from Equicord. The differences are listed under each plugin.

## Install

1. Download the ZIP of the plugin you want from the [latest release](https://github.com/TejasLamba2006/phoecord-equicord-plugins/releases/latest).
2. Run `phoecord install` with the file, for example `phoecord install declutter-0.1.0.zip`, or pick the ZIP under "Add plugin" in the PhoeCord window.
3. PhoeCord lists what the plugin can see and do, and warns that the package is not from its catalog. Say yes and it is switched on.

If PhoeCord runs inside Discord (the usual way on Windows), restart Discord. Messages that are already on screen change the next time they are loaded.

Settings are on PhoeCord's Plugins page, or in `config.toml` under `[plugins.<id>]`. `phoecord remove <id>` uninstalls a plugin.

## MarkdownTables (`markdown_tables`)

```
| Item   | Cost |              Item   │ Cost
|:-------|-----:|              ───────┼─────
| Tea    |    5 |   becomes    Tea    │    5
| Coffee |   12 |              Coffee │   12
```

The result is a code block. It works for new messages, edits, loaded history and forwarded messages. No settings and no extra rights.

Differences from Equicord:

- Your own messages stay as you typed them. If they were changed, editing one would save the drawn table to Discord.
- A table with links, mentions or timestamps also stays as it is, because those would stop working inside a code block.
- Bold, underline and strikethrough marks in cells are dropped, and custom emoji become `:name:`.
- Tables wider than 90 characters get their cells wrapped. There is no scrolling and no Table/Raw switch.
- Tables in code blocks or spoilers are left alone.

## BetterPlusReacts (`better_plus_reacts`)

Type only pluses and one emoji, then send. The number of pluses picks the message, counting up from the newest. You can go back 100 messages.

**This plugin uses Discord's API as you.** It catches the message before it leaves, reads the last few messages of the channel, and adds the reaction from your account. Client mods are against Discord's terms, and automated calls carry some risk for the account. Each reaction takes two requests, and nothing happens unless you send such a message.

If the reaction fails (no permission, not enough messages, an emoji you cannot use), your text is not sent. The client should show it as a failed message, and the PhoeCord log says why. **If the plugin is off or has stopped, `++` and the emoji go out as an ordinary message.**

Differences from Equicord:

- The original changes the client's own `+:emoji:` command, including autocomplete. Here nothing changes while you type.
- Messages that only you can see, such as deleted ones kept by MessageLogger, are not counted.
- With FakeNitro on, an emoji it turns into a link is not recognised, so that message is sent.

There are no settings. The cleanup in the client after a reaction has not been seen live yet; the rest is covered by tests.

## BlurNSFW (`blur_nsfw`)

Pictures and videos in NSFW channels, and in threads under them, show up as Discord spoilers.

| Setting | Default | |
|:---|:---|:---|
| `blurAllChannels` | `false` | Cover them in every channel |
| `ignoredChannels` | empty | Channel or category IDs to leave alone, separated by a space or a comma |

Differences from Equicord:

- You click to uncover instead of hovering, and there is no blur strength.
- Only uploaded files are covered. Previews of links are not.
- It works by adding `SPOILER_` to the file name your client sees, so a file you download may have that in its name.

It asks Discord's API once per channel you open whether the channel is NSFW, and covers the files if it gets no answer. If PhoeCord restarts while a channel is open, new files in it are not covered until the channel's messages load again.

## Declutter (`declutter`)

| Setting | Default | |
|:---|:---|:---|
| `removeNameplate` | `true` | Hide nameplates |
| `removeClanTag` | `true` | Hide server tags |
| `removeAvatarDecoration` | `false` | Hide avatar decorations. Has no effect while PhoeCord's Decor plugin is on |

This is a small part of the original. The gift button and the shop and quest rows are covered by PhoeCord's own HideNitroClutter. Profile effects, name styles, tooltips and the other options are not ported.

Your DM and friend lists arrive in one very large packet that does not fit in a plugin's memory. Declutter reads them from Discord's API (three requests) after each start and cleans them then, so nameplates and tags can show for a few seconds. Restart Discord after changing a setting to bring hidden things back.

## Build

You need Rust 1.88 or newer with the `wasm32-wasip2` target, and Python 3 for the ZIPs.

```sh
cargo test                          # matching and rewriting
scripts/package.sh                  # builds dist/*.zip
cd runtime-tests && cargo test      # loads the built packages in PhoeCord's plugin runtime
```

The tests use made-up data and never contact Discord.

## License

GPL-3.0-or-later, like Vencord and Equicord. Ported files keep the original copyright line: Copyright (c) Vendicated and contributors. This project is not affiliated with Discord, Equicord or PhoeCord.
