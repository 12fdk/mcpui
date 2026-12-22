//! The menu-bar app: event loop, tray menu, stop hotkey, and the Run/Stop controller.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context;
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
use tray_icon::menu::{
    CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{TrayIcon, TrayIconBuilder};

use super::desktop::MacDesktop;
use super::permissions::{self, Permission};
use super::update::{self, Version};
use super::{icons, keychain, login, takeover};
use crate::activity::Activity;
use crate::config::Config;
use crate::desktop::Desktop;
use crate::server::Server;
use crate::state::{AppState, idle_expired};

const RECENT: usize = 10;
const TICK: Duration = Duration::from_secs(2);
const UPDATE_CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

enum UserEvent {
    Menu(MenuEvent),
    HotKey(GlobalHotKeyEvent),
    UpdateChecked {
        manual: bool,
        latest: anyhow::Result<Version>,
    },
    UpdateStaged(anyhow::Result<()>),
}

enum Update {
    /// Not checked yet, or no newer version found.
    None,
    Checking,
    Available(Version),
    Installing(Version),
}

struct Items {
    status: MenuItem,
    run: MenuItem,
    stop: MenuItem,
    perms: Vec<(Permission, MenuItem)>,
    restart: MenuItem,
    copy_setup: MenuItem,
    copy_opencode_setup: MenuItem,
    reset_token: MenuItem,
    recent: Vec<MenuItem>,
    open_log: MenuItem,
    login: CheckMenuItem,
    update: MenuItem,
    quit: MenuItem,
}

struct Controller {
    cfg: Config,
    state: Arc<AppState>,
    desktop: Arc<MacDesktop>,
    rt: tokio::runtime::Runtime,
    server: Option<Server>,
    tray: TrayIcon,
    items: Items,
    note: Option<String>,
    proxy: EventLoopProxy<UserEvent>,
    update: Update,
    last_update_check: Option<Instant>,
}

pub fn run() -> ! {
    let mut event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    event_loop.set_activation_policy(ActivationPolicy::Accessory);

    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e| {
        let _ = proxy.send_event(UserEvent::Menu(e));
    })));
    let proxy = event_loop.create_proxy();
    GlobalHotKeyEvent::set_event_handler(Some(move |e| {
        let _ = proxy.send_event(UserEvent::HotKey(e));
    }));

    // ⌃⌥⌘S stops control from anywhere.
    let hotkeys = GlobalHotKeyManager::new().expect("hotkey manager");
    let stop_key = HotKey::new(
        Some(Modifiers::CONTROL | Modifiers::ALT | Modifiers::META),
        Code::KeyS,
    );
    if let Err(e) = hotkeys.register(stop_key) {
        tracing::error!("cannot register stop hotkey: {e}");
    }

    let proxy = event_loop.create_proxy();
    let mut ctl: Option<Controller> = None;
    event_loop.run(move |event, _, flow| {
        let _ = &hotkeys; // keep the hotkey registered for the life of the loop
        *flow = ControlFlow::WaitUntil(Instant::now() + TICK);
        match event {
            // The tray must be created after the event loop has started.
            Event::NewEvents(StartCause::Init) => {
                let c = Controller::new(proxy.clone());
                c.first_launch_prompts();
                ctl = Some(c);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if let Some(c) = ctl.as_mut() {
                    c.tick();
                }
            }
            Event::UserEvent(UserEvent::Menu(e)) => {
                if let Some(c) = ctl.as_mut()
                    && c.on_menu(&e.id)
                {
                    c.stop("quit");
                    c.close();
                    *flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::HotKey(e)) => {
                if e.id == stop_key.id()
                    && e.state == HotKeyState::Pressed
                    && let Some(c) = ctl.as_mut()
                {
                    c.stop("hotkey ⌃⌥⌘S");
                }
            }
            Event::UserEvent(UserEvent::UpdateChecked { manual, latest }) => {
                if let Some(c) = ctl.as_mut() {
                    c.on_update_checked(manual, latest);
                }
            }
            Event::UserEvent(UserEvent::UpdateStaged(result)) => {
                if let Some(c) = ctl.as_mut() {
                    c.on_update_staged(result);
                }
            }
            Event::LoopDestroyed => {
                if let Some(c) = ctl.as_mut() {
                    c.stop("app exit");
                    c.close();
                }
            }
            _ => {}
        }
    })
}

impl Controller {
    fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        let cfg = Config::load();
        let log = dirs::home_dir().map(|h| h.join("Library/Logs/MCPUI/activity.log"));
        let state = Arc::new(AppState::new(Activity::new(log)));
        let desktop = Arc::new(MacDesktop::new(state.clone()));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");

        let item = |text: &str, enabled: bool| MenuItem::new(text, enabled, None);
        let items = Items {
            status: item("MCPUI — Stopped", false),
            run: item("Run", false),
            stop: item("Stop   (⌃⌥⌘S)", false),
            perms: Permission::ALL
                .iter()
                .map(|&p| (p, item(p.label(), true)))
                .collect(),
            restart: item("Restart MCPUI (after granting)", false),
            copy_setup: item("Copy Claude Code setup command", true),
            copy_opencode_setup: item("Copy OpenCode setup command", true),
            reset_token: item("Reset token", true),
            recent: (0..RECENT).map(|_| item("", false)).collect(),
            open_log: item("Open activity log", true),
            login: CheckMenuItem::new("Launch at login", true, login::enabled(), None),
            update: item("Check for updates", true),
            quit: item("Quit MCPUI", true),
        };
        let recent = Submenu::new("Recent activity", true);
        for r in &items.recent {
            recent.append(r).unwrap();
        }
        let menu = Menu::new();
        let sep = PredefinedMenuItem::separator;
        menu.append_items(&[&items.status, &items.run, &items.stop, &sep()])
            .unwrap();
        for (_, p) in &items.perms {
            menu.append(p).unwrap();
        }
        menu.append_items(&[
            &items.restart,
            &sep(),
            &items.copy_setup,
            &items.copy_opencode_setup,
            &items.reset_token,
            &sep(),
            &recent,
            &items.open_log,
            &items.login,
            &items.update,
            &sep(),
            &items.quit,
        ])
        .unwrap();

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_icon_templated(icons::idle())
            .with_tooltip("MCPUI — Stopped")
            .build()
            .expect("tray icon");

        let mut c = Self {
            cfg,
            state,
            desktop,
            rt,
            server: None,
            tray,
            items,
            note: None,
            proxy,
            update: Update::None,
            last_update_check: None,
        };
        c.listen();
        c.refresh();
        c
    }

    fn first_launch_prompts(&self) {
        for p in Permission::ALL {
            if !p.granted() {
                p.request();
            }
        }
    }

    fn tick(&mut self) {
        if idle_expired(
            self.state.enabled(),
            self.state.idle_for(),
            self.cfg.idle_timeout(),
        ) {
            self.stop(&format!("idle for {} min", self.cfg.idle_minutes));
        }
        if self
            .last_update_check
            .is_none_or(|t| t.elapsed() >= UPDATE_CHECK_EVERY)
        {
            self.check_for_update(false);
        }
        self.refresh();
    }

    fn check_for_update(&mut self, manual: bool) {
        if !matches!(self.update, Update::None) {
            return;
        }
        self.update = Update::Checking;
        self.last_update_check = Some(Instant::now());
        let proxy = self.proxy.clone();
        self.rt.spawn_blocking(move || {
            let latest = update::latest();
            let _ = proxy.send_event(UserEvent::UpdateChecked { manual, latest });
        });
    }

    fn on_update_checked(&mut self, manual: bool, latest: anyhow::Result<Version>) {
        self.update = Update::None;
        match latest {
            Ok(v) if v > Version::current() => self.update = Update::Available(v),
            Ok(_) if manual => self.note = Some("MCPUI is up to date".into()),
            Ok(_) => {}
            Err(e) => {
                tracing::warn!("update check: {e:#}");
                if manual {
                    self.note = Some(format!("Update check failed: {e:#}"));
                }
            }
        }
        self.refresh();
    }

    /// Download and verify in the background; control stays as it is until the swap.
    fn install_update(&mut self, v: Version) {
        let Some(bundle) = update::bundle() else {
            self.note = Some("Update failed: not running from MCPUI.app".into());
            return;
        };
        self.update = Update::Installing(v);
        let proxy = self.proxy.clone();
        self.rt.spawn_blocking(move || {
            let _ = proxy.send_event(UserEvent::UpdateStaged(update::stage(v, &bundle)));
        });
    }

    fn on_update_staged(&mut self, result: anyhow::Result<()>) {
        let swapped = result.and_then(|()| {
            self.stop("update");
            update::swap(&update::bundle().context("not running from MCPUI.app")?)
        });
        match swapped {
            Ok(()) => restart(),
            Err(e) => {
                tracing::error!("update: {e:#}");
                self.note = Some(format!("Update failed: {e:#}"));
                // Check again on the next click: there may be a newer release by then.
                self.update = Update::None;
            }
        }
        self.refresh();
    }

    /// Handle a menu click. Returns true for Quit.
    fn on_menu(&mut self, id: &MenuId) -> bool {
        let i = &self.items;
        if id == i.quit.id() {
            return true;
        } else if id == i.run.id() {
            self.start();
        } else if id == i.stop.id() {
            self.stop("menu");
        } else if id == i.copy_setup.id() || id == i.copy_opencode_setup.id() {
            let token = keychain::token();
            let cmd = if id == i.copy_setup.id() {
                self.cfg.setup_command(&token)
            } else {
                self.cfg.opencode_setup_command(&token)
            };
            self.note = Some(if copy_secret(&cmd) {
                "Setup command copied — paste it in a terminal".into()
            } else {
                "Copy failed".into()
            });
        } else if id == i.reset_token.id() {
            keychain::reset_token();
            // Restart the server so the old token stops working at once.
            let running = self.state.enabled();
            self.stop("token reset");
            self.close();
            if self.listen() {
                if running {
                    self.start();
                }
                self.note = Some("Token reset — copy the setup command again".into());
            }
        } else if id == i.open_log.id() {
            if let Some(p) = self.state.activity.log_path() {
                let _ = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p);
                let _ = std::process::Command::new("/usr/bin/open").arg(p).spawn();
            }
        } else if id == i.login.id() {
            let want = i.login.is_checked();
            if let Err(e) = login::set_enabled(want) {
                self.note = Some(format!("Launch at login: {e}"));
            }
            self.items.login.set_checked(login::enabled());
        } else if id == i.update.id() {
            match self.update {
                Update::Available(v) => self.install_update(v),
                _ => self.check_for_update(true),
            }
        } else if id == i.restart.id() {
            self.stop("restart");
            restart();
        } else if let Some((p, _)) = i.perms.iter().find(|(_, item)| id == item.id()) {
            p.open_settings();
        }
        self.refresh();
        false
    }

    /// Open the port, so clients can connect. Tools stay refused until Run.
    fn listen(&mut self) -> bool {
        if self.server.is_some() {
            return true;
        }
        let token = keychain::token();
        let desktop: Arc<dyn Desktop> = self.desktop.clone();
        match self.rt.block_on(Server::start(
            self.cfg.port,
            token,
            self.state.clone(),
            desktop,
        )) {
            Ok(server) => {
                self.server = Some(server);
                true
            }
            Err(e) => {
                self.note = Some(format!("Could not start: {e:#}"));
                false
            }
        }
    }

    /// Close the port and all connections.
    fn close(&mut self) {
        if let Some(server) = self.server.take() {
            self.rt.block_on(server.stop());
        }
    }

    /// Run: let connected clients use the tools. Retries the port if it was taken.
    fn start(&mut self) {
        if self.state.enabled() || !permissions::all_granted() || !self.listen() {
            return;
        }
        self.state.set_enabled(true);
        self.note = None;
        if !takeover::start(self.state.clone()) {
            self.note = Some("Takeover detection unavailable (see log)".into());
        }
        self.state.activity.record("— control started —");
        self.refresh();
    }

    /// Stop control: refuse every tool call first, then release held keys and
    /// buttons. Clients stay connected.
    fn stop(&mut self, reason: &str) {
        if !self.state.enabled() {
            return;
        }
        self.state.set_enabled(false);
        self.desktop.release_all();
        self.state
            .activity
            .record(format!("— control stopped ({reason}) —"));
        self.refresh();
    }

    fn refresh(&mut self) {
        let running = self.state.enabled();
        let perms_ok = permissions::all_granted();
        let i = &self.items;

        let status = if running {
            format!("MCPUI — Running on 127.0.0.1:{}", self.cfg.port)
        } else {
            "MCPUI — Stopped".to_string()
        };
        i.status.set_text(match &self.note {
            Some(n) => format!("{status} · {n}"),
            None => status.clone(),
        });
        let _ = self.tray.set_tooltip(Some(&status));
        i.run.set_enabled(!running && perms_ok);
        i.run.set_text(if perms_ok {
            "Run"
        } else {
            "Run (grant permissions first)"
        });
        i.stop.set_enabled(running);
        // Every 2 s tick: picks up changes made in System Settings › Login Items.
        i.login.set_checked(login::enabled());

        let (text, clickable) = match self.update {
            Update::None => (format!("Check for updates ({})", Version::current()), true),
            Update::Checking => ("Checking for updates…".into(), false),
            Update::Available(v) => (format!("⬆️ Update to {v} and restart"), true),
            Update::Installing(v) => (format!("Downloading {v}…"), false),
        };
        i.update.set_text(text);
        i.update.set_enabled(clickable);

        for (p, item) in &i.perms {
            if p.granted() {
                item.set_text(format!("✅ {}", p.label()));
                item.set_enabled(false);
            } else {
                item.set_text(format!("❌ {} — Grant…", p.label()));
                item.set_enabled(true);
            }
        }
        i.restart.set_enabled(!perms_ok);

        let recent = self.state.activity.recent(RECENT);
        for (n, item) in i.recent.iter().enumerate() {
            item.set_text(recent.get(n).map(|e| e.line.as_str()).unwrap_or(if n == 0 {
                "(nothing yet)"
            } else {
                ""
            }));
        }

        let _ = if running {
            self.tray.set_icon(Some(icons::active()))
        } else {
            self.tray.set_icon_templated(Some(icons::idle()))
        };
    }
}

/// Relaunch the app (after an update, or because Screen Recording grants only
/// apply after a restart).
fn restart() {
    if let Some(bundle) = update::bundle() {
        let _ = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("sleep 1; /usr/bin/open \"$0\"")
            .arg(bundle)
            .spawn();
    }
    std::process::exit(0);
}

/// Puts text holding the token on the general pasteboard, kept off Universal
/// Clipboard (CurrentHostOnly) and out of clipboard-history apps (ConcealedType).
/// Not via arboard: its set() calls clearContents, which drops CurrentHostOnly.
fn copy_secret(text: &str) -> bool {
    use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions, NSPasteboardTypeString};
    use objc2_foundation::{NSString, ns_string};
    let pb = NSPasteboard::generalPasteboard();
    pb.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    unsafe {
        pb.setString_forType(&NSString::from_str(text), NSPasteboardTypeString)
            && pb.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.ConcealedType"))
    }
}
