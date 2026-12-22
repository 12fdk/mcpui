# MCPUI

A macOS menu-bar app that lets Claude Code or OpenCode on the same Mac see the
screen and use the mouse and keyboard over MCP. You decide when that is allowed: it
starts in **Stop**, you press **Run**, and **Stop**, **⌃⌥⌘S** or **Quit** end it.

MCPUI is built with inspiration from
[DeskDive](https://github.com/lymvista/DeskDive) (Rust, MCP, desktop control
with safety gating). It takes the ideas, not the code: MCPUI is a separate,
much smaller app (a menu-bar switch in front of a small MCP tool set, with no
inference router and no HUD).

<img src="docs/screenshots/menu.png" width="310" alt="The MCPUI menu in the menu bar while control is on: Stop with the ⌃⌥⌘S hotkey, both permissions granted, the setup command, recent activity and Quit.">

- MCP over HTTP on `127.0.0.1:47821` only, with a bearer token from the Keychain
- Claude Code and OpenCode can stay connected in Stop, but every tool call is
  refused until you press **Run**
- Tools: screenshot, displays, mouse, keyboard, apps, windows, open, clipboard
- Pauses the agent while you use the mouse or keyboard, and stops by itself
  after 15 minutes without a tool call
- Logs every action at `~/Library/Logs/MCPUI/activity.log`; typed text and
  clipboard contents are never logged
- **Launch at login** toggle (off by default)
- Self-update from GitHub releases: checks at launch, every 6 hours, or from the
  menu; install only on a click

## Install

1. Open `MCPUI-<version>.dmg` and drag MCPUI to Applications.
2. Start MCPUI. macOS asks for **Accessibility** and **Screen Recording**:
   allow both. To grant one later, use the ❌ items in the menu. After you
   grant Screen Recording, use "Restart MCPUI".
3. In the menu, click **Copy Claude Code setup command** or **Copy OpenCode
   setup command** and paste it in a terminal. You only do this once per
   client. If the token leaks, use **Reset token** and copy the setup command
   again for each client.
4. Press **Run**. The icon turns red while control is on.

## Updates

MCPUI looks for a new [GitHub release](https://github.com/12fdk/mcpui/releases)
at launch and every 6 hours. **Check for updates** in the menu does it at once.
When there is a new version, the item changes to **Update to X and restart**.
Nothing is installed until you click it. MCPUI then downloads the DMG, checks
that it is signed by the same developer, replaces itself and restarts in Stop.

Version 0.1.4 and older cannot update themselves: install the DMG by hand once.

## Security

While control is on, the agent can do anything you can do with a mouse and
keyboard, including opening Terminal and running commands.

- **Who can connect:** the server listens on `127.0.0.1` only and needs the
  bearer token. Requests with a `Host` or `Origin` that is not loopback are
  rejected, so a web page in your browser cannot reach it.
- **Prompt injection:** the agent reads screenshots of web pages, mail and
  documents. Text in them can try to steer the agent into doing something you
  did not ask for. MCPUI cannot tell a good instruction from a bad one.
- **What you control:**
  - Press **Run** only when you need it, and watch what the agent does.
  - **Stop**, **⌃⌥⌘S** or **Quit** end control at once. In Stop the port stays
    open for connections, but no tool works. **Quit** closes the port.
  - Control stops by itself after 15 minutes without a tool call.
  - When you use the mouse or keyboard, agent input pauses for about 3 seconds.
  - The menu shows recent activity, and `activity.log` keeps all of it.
  - **Reset token** makes the old token useless; use it if the token leaks.

## Build

On the Mac: `make test` for the checks, `make release` (`BUMP=patch|minor|major`)
to bump the version, build, notarize and publish a GitHub release, or
`bao-dotenv run -- scripts/make-dmg.sh` for a build only. See CLAUDE.md for the
architecture, the decisions behind it and what still needs checking.

Settings (optional), `~/Library/Application Support/MCPUI/config.toml`:

```toml
port = 47821
idle_minutes = 15   # 0 = never auto-stop
```

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option.
