# MCPUI

A macOS menu-bar app, written in Rust, that lets a local Claude Code or OpenCode
agent control this Mac (screen, mouse, keyboard) over MCP. **You decide when control
is on:** the menu has Run and Stop, the app always starts in Stop, and Quit
ends all control.

Inspiration: [DeskDive](https://github.com/lymvista/DeskDive) (Rust, stdio
MCP, HUD, safety gating). MCPUI is much smaller: no inference router and no
HUD, just a menu-bar switch in front of a small MCP tool set.

Status (2026-12-20): v0.1 is built, signed with Developer ID, notarized and
tested on the Mac (all 15 tools, ⌃⌥⌘S, takeover, Stop → Run reconnect).
Results are in issues #1–#10. Release: `make release` (see Packaging)
(Developer ID cert in the login Keychain, backup in
`kv/shared/DEVELOPER_ID_APPLICATION_P12`; notary key in `kv/repos/mcpui`).

## Decisions (from the owner interview)

| # | Topic | Decision |
|---|---|---|
| 1 | Client | **Claude Code or OpenCode on the same Mac** (OpenCode added 2026-12-22). Claude Desktop and remote agents are out of scope. |
| 2 | Transport | **MCP Streamable HTTP on `127.0.0.1` only** (never `0.0.0.0`/`::`), with a bearer token. |
| 3 | Token | **Persistent, stored in the macOS Keychain.** The menu has "Copy Claude Code setup command", "Copy OpenCode setup command" and "Reset token". |
| 4 | Tools | Screenshot, mouse, keyboard **and** extras (displays, apps/windows, open, clipboard). |
| 5 | Safety | Global stop hotkey, a menu-bar icon that shows when control is active, auto-stop on idle, and an activity log. |
| 6 | Stop | **Stop refuses every tool call, but clients stay connected.** The port is open from launch to Quit (changed 2026-12-22, because OpenCode reports an error and does not retry when the port is closed). The app always launches in Stop. |
| 7 | Packaging | **Developer ID signed + notarized DMG**, dragged into `/Applications`. |
| 8 | Build host | **Built locally on the Mac** with a script. No CI release pipeline. |
| 9 | Permissions | Prompt on first launch. The menu shows ✅/❌ for each permission with "Grant…" links, and **Run is disabled until both are granted**. |
| 10 | Name | **MCPUI**, bundle id **`dk.12f.mcpui`**. |
| 11 | Login item | Menu toggle "Launch at login", **off by default** (SMAppService). |
| 12 | Takeover | When you use the mouse or keyboard yourself, agent input is **paused for ~3 s** and tool calls get "user is active, retry". Control stays on. |
| 13 | Repo | GitHub **`12fdk/mcpui`**, public since 2026-12-20 (it was private before). Tasks go in issues, work goes on feature branches. |
| 14 | Updates | **Check GitHub releases at launch, every 6 h and from the menu; install only on a click** (added 2026-12-22). Never silent, because the app controls the Mac. |

## Why it is one process

macOS gives Accessibility and Screen Recording rights to the **signed app
bundle that makes the calls**. If Claude Code spawned a stdio binary, macOS
would charge the rights to the terminal app. So MCPUI.app does all the control
itself, and Claude Code connects to it over HTTP on loopback. The grants are
tied to the code signature, which is why it must be signed with a stable
Developer ID (ad-hoc builds lose their grants on every rebuild).

## Architecture

```
┌──────────────────────── MCPUI.app (LSUIElement, one process) ───────────────────────┐
│                                                                                      │
│  main thread: AppKit event loop                    background thread: tokio runtime  │
│  ┌──────────────────────────────┐   commands      ┌──────────────────────────────┐   │
│  │ tray (tray-icon + muda)      │ ──────────────▶ │ server controller            │   │
│  │  ● Run / ■ Stop              │   Run / Stop    │  Launch: bind 127.0.0.1:PORT │   │
│  │  Permissions ✅/❌ Grant…     │                 │  Run / Stop: enabled flag    │   │
│  │  Copy setup command          │ ◀────────────── │  Quit: cancel token → drops  │   │
│  │  Reset token                 │  state/events   │        listener + sessions   │   │
│  │  Recent activity (last 10)   │                 │                              │   │
│  │  Launch at login             │                 │ axum + rmcp (Streamable HTTP)│   │
│  │  Quit                        │                 │  middleware: bearer token,   │   │
│  └──────────────────────────────┘                 │  Host/Origin check           │   │
│  global hotkey ⌃⌥⌘S → Stop                        │  tools ─▶ control::*         │   │
│  takeover monitor (listen-only CGEventTap)        └──────────────────────────────┘   │
│                                                                                      │
│  shared state: Arc<AppState> { enabled: AtomicBool, last_call, user_active_until,   │
│                                activity ring buffer, display/scale cache }           │
└──────────────────────────────────────────────────────────────────────────────────────┘
        ▲ http://127.0.0.1:47821/mcp  (Authorization: Bearer <token>)
        │
   Claude Code (same Mac)
```

### Modules (`src/`)

| Module | Job |
|---|---|
| `main.rs` | Sets up NSApplication (accessory policy), the tray, the hotkey and the tokio thread. Starts in Stop. |
| `tray.rs` | Builds and refreshes the menu, swaps the icon (idle = template icon, active = red), handles menu events. |
| `server.rs` | Runs the axum + `rmcp` Streamable HTTP server on `127.0.0.1` with graceful shutdown on a `CancellationToken`. Middleware checks the bearer token (constant-time compare) and rejects any `Origin`/`Host` that is not loopback (DNS-rebinding protection). |
| `tools.rs` | The MCP tool definitions (`rmcp` `#[tool]` macros). Each call checks `enabled` and `user_active_until`, logs to the activity log, then calls `control`. |
| `control/screen.rs` | Captures the screen with ScreenCaptureKit (`SCScreenshotManager`, macOS 14+), downscales to ≤1568 px on the long edge, encodes PNG/JPEG. |
| `control/input.rs` | Posts mouse and keyboard `CGEvent`s. Every event is stamped with a marker in `kCGEventSourceUserData`, so the takeover monitor can ignore our own events. |
| `control/apps.rs` | Uses NSWorkspace / NSRunningApplication / CGWindowList to list and activate apps and windows and to open apps, files and URLs. |
| `control/clipboard.rs` | Reads and writes NSPasteboard text (`arboard`). |
| `permissions.rs` | `AXIsProcessTrustedWithOptions` (prompt), `CGPreflightScreenCaptureAccess` / `CGRequestScreenCaptureAccess`, and deep links into the right System Settings panes. |
| `takeover.rs` | A listen-only CGEventTap for mouse and keyboard. An event without our marker sets `user_active_until = now + 3s`. |
| `macos/update.rs` | Self-update with `curl`, `hdiutil`, `ditto` and `codesign`. The downloaded app must match our Developer ID requirement (team `9643M8PZU4`, bundle id) and the expected version before it replaces the bundle. Needs the release tag `vX.Y.Z` and the asset name `MCPUI-X.Y.Z.dmg`. |
| `token.rs` | Creates a 32-byte random token (base64url) and stores and reads it in the Keychain (`security-framework`, service `dk.12f.mcpui`). |
| `activity.rs` | An in-memory ring buffer (last 50, last 10 shown in the menu) plus an append-only log at `~/Library/Logs/MCPUI/activity.log`. Text typed by the agent is logged as its length only, never its content. |
| `config.rs` | Port (default **47821**), idle timeout (default **15 min**), hotkey. Kept in `~/Library/Application Support/MCPUI/config.toml`, and the defaults work without the file. |

### MCP tools (v1)

Coordinates are in **screenshot image pixels** of the given display, as in
Anthropic's computer-use convention. The server maps them to global points
with the scale saved from that display's last screenshot. The model never has
to handle Retina scale or multi-display offsets.

| Tool | Arguments | Returns |
|---|---|---|
| `list_displays` | — | id, size, scale, main? |
| `screenshot` | `display?` (default main), `format?` png/jpeg | image + width/height + scale |
| `cursor_position` | — | x, y, display |
| `mouse_move` | x, y, display? | ok |
| `mouse_click` | x, y, `button?` left/right/middle, `count?` 1/2/3, `modifiers?` | ok |
| `mouse_drag` | from_x, from_y, to_x, to_y, display? | ok |
| `scroll` | x, y, dx, dy | ok |
| `type_text` | text | ok |
| `key_press` | `keys` e.g. `"cmd+shift+t"`, `"return"` | ok |
| `list_apps` | — | name, bundle id, pid, active? |
| `activate_app` | name or bundle_id | ok |
| `list_windows` | `app?` | title, app, bounds, display |
| `open` | app name/path, file path or URL | ok |
| `clipboard_get` / `clipboard_set` | text | text / ok |

Errors are explicit: `control is stopped by the user` (every tool, in Stop),
`user is active, retry in Ns`,
`permission missing: <name>`.

### Lifecycle and safety

- **Launch:** binds `127.0.0.1:<port>` in the Stop state with the idle icon.
  Clients can connect and list tools, but every tool call is refused. On first launch the app asks for
  Accessibility and Screen Recording. Run is greyed out until both are ✅.
- **Run:** sets `enabled = true` and the icon turns red. If the bind failed at
  launch, the menu shows the error and Run tries again.
- **Stop:** sets `enabled = false` first, so in-flight tool calls bail out
  before posting more events and return no result. It then releases any held
  mouse buttons and modifier keys. The port stays open.
- **No MCP sessions** (`with_legacy_session_mode(false)`): rmcp ends a session
  after 5 idle minutes, and a client can wait in Stop for hours.
- **Reset token:** restarts the server, so the old token stops working at once.
- **Triggers for Stop:** the menu, the global hotkey **⌃⌥⌘S** (Carbon
  `RegisterEventHotKey` via `global-hotkey`, which needs no permission), and
  auto-stop after 15 min without a tool call.
- **Quit:** does Stop, closes the listener, then exits. Because control lives in this process,
  nothing is left running after it is gone.
- **Update:** the download and check run in the background and control stays as
  it is. Then the app does Stop, swaps the bundle and relaunches (in Stop).
- **Takeover:** while you are using the mouse or keyboard (and for 3 s after),
  input tools are refused. Screenshot and read-only tools still work.

### Crates (planned)

`rmcp` (official Rust MCP SDK, `transport-streamable-http-server`), `axum`,
`tokio`, `tokio-util`, `tray-icon` + `muda`, `global-hotkey`, `objc2` +
`objc2-app-kit`, `objc2-foundation`, `objc2-core-graphics`,
`objc2-screen-capture-kit`, `objc2-service-management`, `security-framework`,
`arboard`, `image`, `serde`, `toml`, `tracing`. Use the latest versions that
are at least 2 weeks old, and pin them in `Cargo.lock`.

Minimum macOS: **14 (Sonoma)**, for `SCScreenshotManager`.

## Packaging (built on the owner's Mac)

`scripts/make-dmg.sh` runs on the Mac and does this:

1. `cargo build --release` for `aarch64-apple-darwin` and
   `x86_64-apple-darwin`, then `lipo` them into one universal binary.
2. Assembles `MCPUI.app` from `packaging/Info.plist` (`LSUIElement=true`,
   `CFBundleIdentifier=dk.12f.mcpui`, `LSMinimumSystemVersion=14.0`) and the
   icons in `packaging/`.
3. Runs `codesign --options runtime --timestamp` with the **Developer ID
   Application** cert from the login Keychain and `packaging/MCPUI.entitlements`
   (hardened runtime, no sandbox; the App Store sandbox would forbid input
   injection).
4. Builds the DMG with `hdiutil` (app + `/Applications` link), then signs it.
5. Runs `xcrun notarytool submit --wait` and `xcrun stapler staple`.
   Notarization uses an App Store Connect API key from the vault
   (`kv/repos/mcpui/ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_PRIVATE_KEY` = the .p8
   contents), given to the script with `bao-dotenv run -- scripts/make-dmg.sh`.
   `notarytool` cannot read a `/dev/fd` pipe, so the key goes into a private
   temp file (`mktemp -d`, mode 600) that a `trap` removes when the script ends
   (owner-approved 2026-12-20). The key in the vault is the team key 34KFHQG7Z7.
   `SKIP_NOTARIZE=1` gives a signed build without notarization, and
   `SIGN_ID=-` gives an ad-hoc dev build.

**Releases: `make release` (`BUMP=patch|minor|major`, default patch).** It runs
`make test`, then `scripts/release.sh`, which: checks that it is on a clean
`main` in sync with `origin/main`; bumps the version in `Cargo.toml` and
`Cargo.lock`; commits "Release vX.Y.Z" and tags it; runs
`bao-dotenv run -- scripts/make-dmg.sh`; then pushes `main` and the tag and
creates the GitHub release with the DMG and a `.sha256` file
(`--generate-notes`). If the build fails, the commit and tag are removed again
and nothing is pushed. The release commit goes straight to `main` (the only
exception to feature branches). The repo is public, so anyone can download a release.

Install: open the DMG, drag MCPUI to Applications, launch it and grant the
two permissions. Then use "Copy Claude Code setup command", which copies
the command below. It starts with a space, so zsh/bash keep it out of history
when `HIST_IGNORE_SPACE`/`ignorespace` is set, and the clipboard entry is
marked `org.nspasteboard.ConcealedType` (clipboard-history apps skip it) and
`CurrentHostOnly` (kept off Universal Clipboard):

```
 claude mcp remove --scope user mcpui 2>/dev/null; \
claude mcp add --transport http --scope user mcpui http://127.0.0.1:47821/mcp \
  --header "Authorization: Bearer <token>"
```

"Copy OpenCode setup command" copies this in the same way (`mcp add` replaces
an old entry, checked with opencode 2.5.1):

```
 opencode mcp add --global mcpui --url http://127.0.0.1:47821/mcp \
  --header "Authorization=Bearer <token>"
```

## Working in this repo

```sh
make help                        # list the make targets
make test                        # fmt --check, clippy -D warnings, cargo test: run before every PR and merge
cargo test                       # MCP server + tools against the fake desktop (any OS)
cargo run                        # Linux: --dev mode, fake desktop, prints a token
cargo run -- --dev               # Mac: same, without the menu-bar app
make release                     # Mac only: bump, build, notarize, publish (see Packaging)
scripts/make-dmg.sh              # Mac only, build without releasing, see Packaging
```

On the spark the system toolchain is read-only. A user-local one with the
macOS std lives in `~/.rustup-local`. Type-check the macOS code with:
`RUSTUP_HOME=~/.rustup-local PATH=~/.rustup-local/toolchains/stable-aarch64-unknown-linux-gnu/bin:$PATH cargo check --target aarch64-apple-darwin`.

Code layout: the shared code (`server`, `tools`, `geometry`, `keys`, `state`,
`activity`, `config`, the `Desktop` trait in `desktop.rs`, and `fake.rs`)
is plain Rust. Everything that calls macOS is in `src/macos/`.

- Agents on the spark (Linux, aarch64) **cannot build, sign or run** the app.
  They can write code and run `cargo check --target aarch64-apple-darwin`
  (after `rustup target add`) to catch type errors. Linking, running, signing
  and permission tests happen on the owner's Mac.
- Keep macOS FFI inside `control/`, `permissions.rs`, `takeover.rs` and
  `token.rs`, so the MCP and server logic stays plain Rust and can be tested
  on Linux (`cargo test` with the macOS parts behind `#[cfg(target_os = "macos")]`).
- Never bind anything but loopback. Never log typed text or clipboard
  contents. Never print the token except through the "copy setup command"
  menu item.

## Open items

- Idle auto-stop (15 min) is not yet tested on the Mac.
- `key_press` uses US-ANSI key positions. On a Danish layout, letters and
  digits work, but punctuation keys may differ. `type_text` is
  layout-independent. `key_press` does not accept a modifier alone (`shift`).
- Screen Recording grants only apply after a restart; the menu's "Restart
  MCPUI" item exists for that.
- Verified on the Mac: the listen-only CGEventTap needs Accessibility only (no
  Input Monitoring); posted events keep the `kCGEventSourceUserData` marker;
  Claude Code reconnects after Stop → Run; `notarytool` cannot read `/dev/fd`.
