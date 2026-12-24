use crate::engine::{Engine, Params};
use crate::i18n::{tr, LANG};
use crate::{presets, sys, update};
use eframe::egui;

mod fxui;
mod layouts;

pub const EQ_BANDS: usize = 10;

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Dashboard,
    Settings,
    About,
}

pub struct AppEntry {
    pub name: String,
    pub volume: f32,
    pub muted: bool,
    pub pids: Vec<u32>,
    pub peak: f32,
    /// plays on the default (engine) device: can be boosted above 100 %
    pub on_engine: bool,
}

// Shared with the tray menu handler, which must work even when the window is hidden
// (a hidden window may not run `update`, so Open / On-Off / Quit act directly from the handler).
static ENGINE_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

type Target = std::sync::Arc<std::sync::Mutex<Option<(String, String)>>>;

struct Ctl {
    restore: Option<String>,
    virt: Option<(String, String)>,
    out: Option<String>,
    target: Option<Target>,
}
static CTL: std::sync::Mutex<Ctl> = std::sync::Mutex::new(Ctl { restore: None, virt: None, out: None, target: None });

// Flyout (layout D): opened by a click on the tray icon, drawn by `App::flyout` in its own small window.
struct Fly {
    open: bool,
    skip_up: bool, // a double click opened the window: its second button release must not reopen the flyout
    pos: (f32, f32), // top-centre of the tray icon, physical pixels
    left_at: Option<std::time::Instant>,
    seen: Option<std::time::Instant>, // last pointer event on the icon: a lost Leave event must not leave the panel open
}
/// Left click on the tray icon: open the flyout, or close it.
fn click_flyout(rect: &tray_icon::Rect) {
    if let Ok(mut f) = FLY.lock() {
        if std::mem::take(&mut f.skip_up) {
            return;
        }
        f.open = !f.open;
        f.pos = (rect.position.x as f32 + rect.size.width as f32 / 2.0, rect.position.y as f32);
        f.left_at = None;
        f.seen = Some(std::time::Instant::now());
    }
}

/// Pointer on the icon (`true`) or leaving it: only decides how long an open flyout stays.
fn pointer_on_icon(on: bool) {
    if let Ok(mut f) = FLY.lock() {
        let now = std::time::Instant::now();
        f.left_at = (!on).then_some(now);
        if on {
            f.seen = Some(now);
        }
    }
}

static FLY: std::sync::Mutex<Fly> = std::sync::Mutex::new(Fly { open: false, skip_up: false, pos: (0.0, 0.0), left_at: None, seen: None });

// Short on-screen notice near the tray (drawn by `App::show_toast`).
static TOAST: std::sync::Mutex<Option<(String, std::time::Instant)>> = std::sync::Mutex::new(None);
fn toast(msg: impl Into<String>) {
    if let Ok(mut t) = TOAST.lock() {
        *t = Some((msg.into(), std::time::Instant::now()));
    }
}

// "Mute all": engine silence when the engine runs, otherwise the output device is muted.
static MUTE_ALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Output devices we muted and must unmute (one that is unplugged stays here until it comes back).
static EP_MUTED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn release_mute() {
    if let Ok(mut v) = EP_MUTED.lock() {
        if !v.is_empty() {
            v.retain(|id| !sys::set_endpoint_mute(id, false));
            sys::set_guard_muted(&v);
        }
    }
}
fn tray_mute() {
    use std::sync::atomic::Ordering::SeqCst;
    MUTE_ALL.store(!MUTE_ALL.load(SeqCst), SeqCst);
}

// Session volumes without ducking nor boost, so that quitting gives every app its real volume back.
static DUCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DUCK_ORIG: std::sync::Mutex<Vec<(Vec<u32>, f32, bool)>> = std::sync::Mutex::new(Vec::new());
fn restore_ducked() {
    if DUCKED.load(std::sync::atomic::Ordering::SeqCst) {
        if let Ok(v) = DUCK_ORIG.lock() {
            for (pids, vol, muted) in v.iter() {
                sys::set_app(pids, *vol, *muted);
            }
        }
    }
}

/// Engine gain: the highest level wanted (1.0 = 100 %) among the apps playing through the engine, at least 1.0.
fn engine_gain(levels: impl Iterator<Item = f32>) -> f32 {
    levels.fold(1.0, f32::max)
}

/// Windows session volume for an app wanting `volume` % : the engine multiplies by `gain`, so divide it out (a session caps at 100 %).
fn session_level(volume: f32, gain: f32, on_engine: bool) -> f32 {
    (volume / 100.0 / if on_engine { gain } else { 1.0 }).min(1.0)
}

/// Volume (%) wanted for a session read at `raw`. The boost and the ducking are only undone on a session we have already set:
/// an app seen for the first time (`new`) takes its remembered volume, or keeps its own.
fn wanted_volume(raw: f32, gain: f32, duck: f32, new: bool, saved: Option<f32>) -> f32 {
    if new { saved.unwrap_or(raw * 100.0) } else { (raw * 100.0 * gain / duck).min(150.0) }
}

/// Volume to remember. Without the engine an app is capped at 100 %: that must not erase the boost chosen earlier.
fn volume_to_save(now: f32, boostable: bool, saved: Option<f32>) -> f32 {
    match saved {
        Some(s) if !boostable && s > 100.0 && now >= 99.5 => s,
        _ => now,
    }
}

/// Default output to set in Windows, if any. The lock enforces it all the time; otherwise only when the engine starts, stops
/// or fails (`changed`), and an output the user picked in Windows is left alone.
fn default_to_set<'a>(active: bool, changed: bool, lock: bool, cur: &str, virt: Option<&'a str>, pinned: Option<&'a str>) -> Option<&'a str> {
    let want = if active { virt } else { pinned }?;
    (want != cur && (lock || (changed && (active || virt == Some(cur))))).then_some(want)
}

/// "1,2,3" -> N numbers clamped to lo..=hi; None when the count is wrong or a value is not a finite number.
fn parse_floats<const N: usize>(v: &str, lo: f32, hi: f32) -> Option<[f32; N]> {
    let g: Vec<f32> = v.split(',').map(|x| x.trim().parse::<f32>().ok().filter(|x| x.is_finite())).collect::<Option<_>>()?;
    <[f32; N]>::try_from(g).ok().map(|a| a.map(|x| x.clamp(lo, hi)))
}

/// Apps whose volume is worth remembering: not unnamed processes ("PID 123") nor SysSound's own builds.
fn remember(name: &str) -> bool {
    !name.starts_with("PID ") && !name.to_lowercase().starts_with("syssound")
}

/// Height really used by `add`. A CentralPanel's own `min_rect` fills the whole window, so measuring it never lets the window shrink.
fn content_height(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) -> f32 {
    ui.vertical(add).response.rect.height()
}

/// One smoothing step of the ducking gain: fast attack (3/s), slow release (0.8/s), snaps back to exactly 1.0.
fn duck_step(old: f32, target: f32, dt: f32) -> f32 {
    let g = if target < old { (old - dt * 3.0).max(target) } else { (old + dt * 0.8).min(target) };
    if (g - 1.0).abs() < 0.002 { 1.0 } else { g }
}

fn tray_toggle() {
    use std::sync::atomic::Ordering::SeqCst;
    let on = !ENGINE_ON.load(SeqCst);
    ENGINE_ON.store(on, SeqCst);
    let Ok(c) = CTL.lock() else { return };
    if let Some(t) = &c.target {
        *t.lock().unwrap() = match (on, &c.virt, &c.out) {
            (true, Some((_, vn)), Some(o)) => Some((vn.clone(), o.clone())),
            _ => None,
        };
    }
    // Off the event-loop thread: SetDefaultEndpoint can block, which froze the tray icon events.
    let id = match (on, &c.virt, &c.restore) {
        (true, Some((vid, _)), _) => Some(vid.clone()),
        (_, _, Some(r)) => Some(r.clone()),
        _ => None,
    };
    drop(c);
    if let Some(id) = id {
        std::thread::spawn(move || {
            sys::init();
            sys::set_default(&id);
        });
    }
}

fn tray_quit() -> ! {
    sys::remove_pear_item();
    release_mute();
    if let Ok(c) = CTL.lock() {
        if let (Some(_), Some(r)) = (&c.virt, &c.restore) {
            sys::set_default(r);
        }
    }
    restore_ducked(); // after the output change: the boosted engine must not play the raised sessions
    std::process::exit(0)
}

/// Quits cleanly (output restored) and starts a fresh instance that waits for this one to be gone.
pub fn tray_restart() -> ! {
    use std::os::windows::process::CommandExt;
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(["--wait", &std::process::id().to_string()]).creation_flags(0x0800_0000).spawn();
    }
    tray_quit()
}

#[derive(PartialEq)]
enum Tray {
    Open,
}

pub struct App {
    panel: Panel,
    devices: Vec<sys::Device>,
    pinned: Option<String>,
    lock_output: bool,
    shell_icon: bool,
    pear_text: String,
    url_registered: bool,
    apps: Vec<AppEntry>,
    engine: Option<Engine>,
    engine_on: bool,
    virt: Option<sys::Device>,
    gain: f32,
    presets: Vec<presets::Preset>,
    n_builtin: usize,
    dirty: bool,
    new_name: String,
    eq_gain: [f32; EQ_BANDS],
    eq_selected_preset: usize,
    /// effect levels 0..10: [bass, surround, clarity, dynamic boost (compressor), limiter (0/1), ambience]
    fx: [f32; 6],
    /// per-band bandwidth (Q) of the equalizer
    eq_q: [f32; EQ_BANDS],
    master_volume: f32,
    last_refresh: std::time::Instant,
    tray: Option<(tray_icon::TrayIcon, tray_icon::menu::MenuItem, tray_icon::menu::MenuItem)>,
    mute_all: bool,
    balance: f32, // -10 (left) .. +10 (right)
    mono: bool,
    duck_on: bool,
    duck_level: f32, // volume kept by the other apps while a voice app talks (0.1..0.9)
    duck_prio: std::collections::BTreeMap<String, bool>, // explicit user choice per app name
    duck_gain: f32,
    duck_applied: f32,
    duck_hold: std::time::Instant,
    last_duck: std::time::Instant,
    /// running voice apps that have no audio session yet (idle Discord...)
    idle_voice: Vec<String>,
    tray_rx: Option<std::sync::mpsc::Receiver<Tray>>,
    quitting: bool,
    saved_apps: std::collections::BTreeMap<String, (f32, bool)>,
    /// sessions already set: (pid, on the default output, engine active). Any other combination is a new Windows session.
    restored: std::collections::HashSet<(u32, bool, bool)>,
    was_active: bool,
    was_failed: bool,
    /// "mute all" is applied to the output device itself
    ep_mute: bool,
    last_saved: String,
    notice: String,
    /// effect test in progress: (effect index, start, playing stream)
    fx_test: Option<(usize, std::time::Instant, cpal::Stream)>,
    /// first click on "Rétablir" arms it for 4 s, the second one confirms
    reset_armed: Option<std::time::Instant>,
    /// height available to the dashboard (the central panel scrolls when the window is smaller than the content)
    view_h: f32,
    fly_inside: bool,
    painted: bool,
    fly_h: f32,
    /// Some(frames drawn so far) while starting hidden in the tray (--tray)
    pub start_hidden: Option<u8>,
    icon_set: bool,
    last_trim: std::time::Instant,
    last_tray_try: std::time::Instant,
    known_devs: std::collections::HashSet<String>,
    prev_pinned: Option<String>,
    auto_switch: bool,
    spec: Vec<f32>,
    ghosted: bool,
    prev_engine_on: bool,
    styled: bool,
    page: u8,
}

impl Default for App {
    fn default() -> Self {
        sys::init();
        let mut a = Self {
            panel: Panel::Dashboard,
            devices: vec![],
            pinned: None,
            lock_output: true,
            shell_icon: false,
            pear_text: "?".into(), // not empty: the first pass removes an item left behind by a killed run, when the setting is off
            url_registered: false,
            apps: vec![],
            engine: None,
            engine_on: true,
            virt: None,
            gain: 1.0,
            presets: presets::load(),
            n_builtin: presets::BUILTIN.len(),
            dirty: false,
            new_name: String::new(),
            eq_gain: [0.0; EQ_BANDS],
            eq_selected_preset: 0,
            fx: [0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            eq_q: [crate::engine::Q_DEFAULT; EQ_BANDS],
            master_volume: sys::master(),
            last_refresh: std::time::Instant::now() - std::time::Duration::from_secs(10),
            tray: None,
            mute_all: false,
            balance: 0.0,
            mono: false,
            duck_on: false,
            duck_level: 0.35,
            duck_prio: Default::default(),
            duck_gain: 1.0,
            duck_applied: 1.0,
            duck_hold: std::time::Instant::now(),
            last_duck: std::time::Instant::now(),
            idle_voice: vec![],
            tray_rx: None,
            quitting: false,
            saved_apps: Default::default(),
            restored: Default::default(),
            was_active: false,
            was_failed: false,
            ep_mute: false,
            last_saved: String::new(),
            notice: String::new(),
            fx_test: None,
            reset_armed: None,
            view_h: 600.0,
            fly_inside: false,
            painted: false,
            fly_h: 200.0,
            start_hidden: None,
            icon_set: false,
            last_trim: std::time::Instant::now(),
            last_tray_try: std::time::Instant::now(),
            known_devs: Default::default(),
            prev_pinned: None,
            auto_switch: true,
            spec: vec![0.0; 32],
            ghosted: false,
            prev_engine_on: true,
            styled: false,
            page: 0,
        };
        // No engine while taking a check screenshot: it would switch the real default device.
        if std::env::var("EFRAME_SCREENSHOT_TO").is_err() {
            a.engine = Some(Engine::start());
            if let Ok(mut v) = EP_MUTED.lock() {
                *v = sys::guard_muted(); // left muted by a killed run: the first refresh gives them back
            }
        }
        a.pinned = sys::default_id();
        a.load_settings();
        ENGINE_ON.store(a.engine_on, std::sync::atomic::Ordering::SeqCst); // the saved ON/OFF state was never applied
        a.prev_engine_on = a.engine_on;
        #[cfg(feature = "shots")]
        a.test_hooks();
        // no refresh() here: the first frame is drawn first (see poll_audio); the device/session scan costs ~25 ms
        if std::env::var("EFRAME_SCREENSHOT_TO").is_err() {
            update::spawn_checker();
        }
        a
    }

}

impl App {
    /// Screenshot builds only (`--features shots`): environment switches to reach every screen without clicking.
    /// SYSSOUND_PAGE=0|1|2|3, SYSSOUND_PANEL=settings|about, SYSSOUND_FAKE_UPDATE=0.9.9, SYSSOUND_FLYOUT=1.
    #[cfg(feature = "shots")]
    fn test_hooks(&mut self) {
        if let Ok(v) = std::env::var("SYSSOUND_PAGE") {
            self.page = v.parse().unwrap_or(0);
        }
        match std::env::var("SYSSOUND_PANEL").as_deref() {
            Ok("settings") => self.panel = Panel::Settings,
            Ok("about") => self.panel = Panel::About,
            _ => {}
        }
        if let Ok(v) = std::env::var("SYSSOUND_FAKE_UPDATE") {
            *update::NEW.lock().unwrap() = Some(v);
        }
        if std::env::var("SYSSOUND_FLYOUT").is_ok() {
            if let Ok(mut f) = FLY.lock() {
                f.open = true;
                f.pos = (1000.0, 700.0);
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.engine_on = ENGINE_ON.load(std::sync::atomic::Ordering::SeqCst);
        if !self.icon_set && std::env::var("EFRAME_SCREENSHOT_TO").is_err() {
            self.icon_set = sys::set_window_icon(&crate::icon::icon_rgba(64), 64);
        }
        self.tray_events(ctx);
        // Explorer may not be ready at logon, so the tray icon can fail at first: retry until it exists.
        if self.tray.is_none() && std::env::var("EFRAME_SCREENSHOT_TO").is_err() && self.last_tray_try.elapsed().as_secs() >= 3 {
            self.last_tray_try = std::time::Instant::now();
            self.init_tray(ctx);
        }
        // --tray start: hide after 3 frames, again after ~3 s (the taskbar button can appear late). If there is still no
        // tray icon after ~6 s nothing could reopen the window, so show it.
        if let Some(n) = self.start_hidden {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            self.start_hidden = match n {
                3 => {
                    sys::hide_window();
                    self.ghosted = true;
                    Some(4)
                }
                30 if self.tray.is_some() => {
                    sys::hide_window();
                    Some(31)
                }
                60 => {
                    if self.tray.is_none() {
                        sys::show_window();
                    }
                    None
                }
                _ => Some(n + 1),
            };
        }
        self.poll_audio(ctx);
        if self.fx_test.as_ref().is_some_and(|t| t.1.elapsed().as_secs_f32() > 4.2) {
            self.fx_test = None;
        }
        if self.fx_test.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.engine_on != self.prev_engine_on {
            self.prev_engine_on = self.engine_on;
            toast(if self.engine_on { tr("SysSound activé", "SysSound on") } else { tr("SysSound désactivé", "SysSound off") });
        }
        if update::take_fresh() {
            toast(tr("Nouvelle version de SysSound disponible", "A new SysSound version is available"));
        }
        self.sync_mute();
        self.update_duck();
        self.update_spectrum(ctx);
        self.push_params();
        if !self.styled {
            self.styled = true;
            layouts::apply_style(ctx);
            if std::env::var("EFRAME_SCREENSHOT_TO").is_err() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false)); // own title bar
            }
        }
        self.fx_top_bar(ctx);
        self.fx_bottom(ctx);
        self.fx_side(ctx);
        self.flyout(ctx);
        self.show_toast(ctx);
        match self.panel {
            Panel::Dashboard => self.dashboard(ctx),
            Panel::Settings => self.show_settings(ctx),
            Panel::About => self.show_about(ctx),
        }
        ENGINE_ON.store(self.engine_on, std::sync::atomic::Ordering::SeqCst);
    }

    // Give the sound back to the real device: the virtual one has no listener once we quit.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        sys::remove_pear_item();
        release_mute();
        self.save_settings();
        if let (Some(_), Some(p)) = (&self.virt, &self.pinned) {
            sys::set_default(p);
        }
        restore_ducked();
    }
}

impl App {
    /// System-tray icon: left click opens the flyout, double click the window, right click shows Open / On-Off / Quit.
    pub fn init_tray(&mut self, ctx: &egui::Context) {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        let (open, toggle, quit) = (MenuItem::new(tr("Ouvrir SysSound", "Open SysSound"), true, None), MenuItem::new(tr("Désactiver", "Disable"), true, None), MenuItem::new(tr("Quitter", "Quit"), true, None));
        let mute = MenuItem::new(tr("Couper tout le son", "Mute all sound"), true, None);
        let restart = MenuItem::new(tr("Relancer SysSound", "Restart SysSound"), true, None);
        let id_restart = restart.id().clone();
        let menu = Menu::new();
        if menu.append_items(&[&open, &toggle, &mute, &restart, &PredefinedMenuItem::separator(), &quit]).is_err() {
            return;
        }
        let Ok(icon) = tray_icon::Icon::from_rgba(crate::icon::icon_rgba(32), 32, 32) else { return };
        let Ok(tray) = TrayIconBuilder::new().with_menu(Box::new(menu)).with_menu_on_left_click(false).with_tooltip("SysSound").with_icon(icon).build() else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let (id_open, id_toggle, id_quit, id_mute) = (open.id().clone(), toggle.id().clone(), quit.id().clone(), mute.id().clone());
        let (tx1, c1) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            if e.id == id_quit {
                tray_quit();
            }
            if e.id == id_restart {
                tray_restart();
            }
            if e.id == id_mute {
                tray_mute();
                c1.request_repaint();
                return;
            }
            if e.id == id_toggle {
                tray_toggle();
            } else if e.id == id_open {
                sys::show_window();
            } else {
                return;
            }
            let _ = tx1.send(Tray::Open);
            c1.request_repaint(); // wake the loop even when the window is hidden
        }));
        let c2 = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            match e {
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } => {
                    click_flyout(&rect);
                    c2.request_repaint();
                }
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                    if let Ok(mut f) = FLY.lock() {
                        f.open = false;
                        f.skip_up = true;
                    }
                    sys::show_window();
                    let _ = tx.send(Tray::Open);
                    c2.request_repaint();
                }
                TrayIconEvent::Click { button: MouseButton::Middle, button_state: MouseButtonState::Up, .. } => {
                    tray_mute(); // middle click on the icon = mute / unmute everything
                    c2.request_repaint();
                }
                TrayIconEvent::Enter { .. } | TrayIconEvent::Move { .. } => {
                    pointer_on_icon(true);
                    c2.request_repaint();
                }
                TrayIconEvent::Leave { .. } => {
                    pointer_on_icon(false);
                    c2.request_repaint();
                }
                _ => {}
            }
        }));
        self.tray = Some((tray, toggle, mute));
        self.tray_rx = Some(rx);
    }

    /// Small always-on-top window above the tray icon: master + per-app volume, effect toggles, open button.
    fn flyout(&mut self, ctx: &egui::Context) {
        let (open, pos, left_at, seen) = match FLY.lock() {
            Ok(f) => (f.open, f.pos, f.left_at, f.seen),
            Err(_) => return,
        };
        if !open {
            self.fly_inside = false;
            return;
        }
        if !self.fly_inside && (left_at.is_some_and(|t| t.elapsed().as_millis() > 900) || seen.is_some_and(|t| t.elapsed().as_secs() >= 4)) {
            if let Ok(mut f) = FLY.lock() {
                f.open = false;
            }
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
        let ppp = ctx.pixels_per_point();
        let (w, h) = (330.0, self.fly_h);
        // Above the icon; below it when the bar is at the top of the screen.
        let above = pos.1 / ppp - h - 8.0;
        let at = egui::pos2((pos.0 / ppp - w / 2.0).max(0.0), if above >= 0.0 { above } else { pos.1 / ppp + 40.0 });
        let builder = egui::ViewportBuilder::default()
            .with_title("SysSound mini")
            .with_inner_size([w, h])
            .with_position(at)
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false);
        let bgc = layouts::pal().bg;
        let (mut inside, mut changed, mut open_main, mut content_h) = (false, false, false, h);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("flyout"), builder, |fc, _| {
            let border = egui::Stroke::new(1.0_f32, layouts::pal().accent.gamma_multiply(0.55));
            egui::CentralPanel::default().frame(egui::Frame::default().fill(bgc).stroke(border).inner_margin(12.0)).show(fc, |ui| {
                content_h = content_height(ui, |ui| self.flyout_ui(ui, &mut changed, &mut open_main)) + 26.0;
            });
            inside = fc.input(|i| i.pointer.has_pointer());
        });
        let want_h = content_h.clamp(120.0, 700.0);
        if (want_h - self.fly_h).abs() > 2.0 {
            self.fly_h = want_h; // dead band: never chase our own rounding, the window must not creep
        }
        if changed {
            self.apply_volumes();
        }
        if let Ok(mut f) = FLY.lock() {
            if inside {
                f.left_at = None;
            } else if self.fly_inside {
                f.left_at = Some(std::time::Instant::now());
                f.seen = f.left_at; // the time spent in the panel must not count as "pointer lost"
            }
            if open_main {
                f.open = false;
            }
        }
        self.fly_inside = inside;
        if open_main {
            sys::show_window();
            self.ghosted = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    fn tray_events(&mut self, ctx: &egui::Context) {
        use egui::ViewportCommand as V;
        let evs: Vec<Tray> = self.tray_rx.as_ref().map(|r| r.try_iter().collect()).unwrap_or_default();
        for e in evs {
            match e {
                Tray::Open => {
                    self.ghosted = false;
                    ctx.send_viewport_cmd(V::Visible(true));
                    ctx.send_viewport_cmd(V::Minimized(false));
                    ctx.send_viewport_cmd(V::Focus);
                }
            }
        }
        if let Some((_, item, _)) = &self.tray {
            item.set_text(if self.engine_on { tr("Désactiver", "Disable") } else { tr("Activer", "Enable") });
        }
        // Closing or minimising sends the window to the tray instead of quitting.
        if self.tray.is_some() && !self.quitting {
            // hide_window only when not already hidden: repeating it would flash the taskbar button
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(V::CancelClose);
                if !sys::is_ghost() {
                    sys::hide_window();
                }
                self.ghosted = true;
            } else if ctx.input(|i| i.viewport().minimized == Some(true)) {
                ctx.send_viewport_cmd(V::Minimized(false));
                if !sys::is_ghost() {
                    sys::hide_window();
                }
                self.ghosted = true;
            }
        }
    }

    fn active(&self) -> bool {
        self.engine.is_some() && self.engine_on && self.virt.is_some() && !self.failed()
    }

    /// The engine cannot run (device busy, unsupported format...): the sound goes to the real output meanwhile.
    fn failed(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| e.failed.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Why effects and boost are off, for the user.
    fn inactive_reason(&self) -> &'static str {
        if self.virt.is_none() {
            tr("aucun périphérique virtuel (voir Paramètres)", "no virtual device (see Settings)")
        } else if self.engine_on {
            tr("erreur du moteur audio, nouvel essai en cours (voir Paramètres)", "audio engine error, retrying (see Settings)")
        } else {
            tr("SysSound est désactivé", "SysSound is off")
        }
    }

    fn refresh(&mut self) {
        self.last_refresh = std::time::Instant::now();
        let all = sys::devices();
        self.virt = all.iter().find(|d| sys::is_virtual(&d.name)).map(|d| sys::Device { id: d.id.clone(), name: d.name.clone() });
        self.devices = all.into_iter().filter(|d| !sys::is_virtual(&d.name)).collect();
        // New output plugged in (USB / Bluetooth headset...): switch to it, and come back when it goes away.
        let ids: std::collections::HashSet<String> = self.devices.iter().map(|d| d.id.clone()).collect();
        if !self.known_devs.is_empty() {
            let new = self.devices.iter().find(|d| !self.known_devs.contains(&d.id)).map(|d| (d.id.clone(), d.name.clone()));
            if let (true, Some((id, name))) = (self.auto_switch, new) {
                if self.pinned.as_ref() != Some(&id) {
                    self.prev_pinned = self.pinned.clone();
                    self.pinned = Some(id);
                    toast(format!("{} {}", tr("Nouvelle sortie :", "New output:"), name));
                }
            }
            if let Some(prev) = self.prev_pinned.clone() {
                let pin_gone = self.pinned.as_ref().is_some_and(|p| !ids.contains(p));
                if pin_gone && ids.contains(&prev) {
                    let name = self.devices.iter().find(|d| d.id == prev).map(|d| d.name.clone()).unwrap_or_default();
                    self.pinned = Some(prev);
                    self.prev_pinned = None;
                    toast(format!("{} {}", tr("Retour sur", "Back to"), name));
                }
            }
        }
        self.known_devs = ids;
        // Pinned device vanished (e.g. headset unplugged) or was the virtual one at startup: fall back.
        if !self.devices.iter().any(|d| Some(&d.id) == self.pinned.as_ref()) {
            let keep = self.pinned.is_some() && !self.lock_output && !self.active(); // the engine always needs a real output
            if !keep {
                self.pinned = self.devices.first().map(|d| d.id.clone()).or(self.pinned.take());
            }
        }
        // "Output changes by itself after a headset" fix: keep the wanted default device.
        let (active, failed) = (self.active(), self.engine_on && self.failed());
        if failed && !self.was_failed {
            toast(tr("Erreur du moteur audio : son sans effets", "Audio engine error: sound without effects"));
        }
        self.was_failed = failed;
        if let Some(cur) = sys::default_id() {
            let changed = active != self.was_active || failed;
            match default_to_set(active, changed, self.lock_output, &cur, self.virt.as_ref().map(|d| d.id.as_str()), self.pinned.as_deref()) {
                None => self.was_active = active,
                Some(w) => {
                    if sys::set_default(w) {
                        self.was_active = active;
                        if !changed {
                            toast(tr("Sortie audio remise sur l'appareil choisi", "Audio output put back on the chosen device"));
                        }
                    }
                }
            }
        }
        self.sync_endpoint_mute();
        if let Some(e) = &self.engine {
            let out = self.devices.iter().find(|d| Some(&d.id) == self.pinned.as_ref()).map(|d| d.name.clone());
            *e.target.lock().unwrap() = match (&self.virt, out) {
                (Some(v), Some(o)) if self.engine_on => Some((v.name.clone(), o)),
                _ => None,
            };
        }
        if let Ok(mut c) = CTL.lock() {
            c.restore = self.pinned.clone();
            c.virt = self.virt.as_ref().map(|v| (v.id.clone(), v.name.clone()));
            c.out = self.devices.iter().find(|d| Some(&d.id) == self.pinned.as_ref()).map(|d| d.name.clone());
            c.target = self.engine.as_ref().map(|e| e.target.clone());
        }
        if let (Some(_), Ok(m)) = (&self.engine, EP_MUTED.lock()) {
            sys::write_guard(active, self.virt.as_ref().map_or("", |v| v.id.as_str()), self.pinned.as_deref().unwrap_or(""), &m);
        }
        let g = if active { self.gain } else { 1.0 };
        let mut seen = std::collections::HashSet::new();
        let mut restore = false;
        let mut apps = vec![];
        for s in sys::sessions() {
            let keys: Vec<_> = s.pids.iter().map(|p| (*p, s.on_default, active)).collect();
            let new = keys.iter().any(|k| !self.restored.contains(k));
            seen.extend(keys);
            restore |= new;
            let saved = self.saved_apps.get(&s.name).copied();
            let duck = if self.is_prio(&s.name) { 1.0 } else { self.duck_applied };
            apps.push(AppEntry {
                volume: wanted_volume(s.volume, if s.on_default { g } else { 1.0 }, duck, new, saved.map(|v| v.0)),
                muted: saved.filter(|_| new).map_or(s.muted, |v| v.1),
                name: s.name,
                pids: s.pids,
                peak: s.peak,
                on_engine: s.on_default,
            });
        }
        self.apps = apps;
        self.restored = seen;
        self.master_volume = sys::master();
        if !self.ghosted {
            self.idle_voice = sys::running_voice_apps().into_iter().filter(|n| !self.apps.iter().any(|a| &a.name == n)).collect();
        }
        if restore {
            self.apply_volumes();
        } else {
            self.remember_volumes();
        }
        self.save_settings();
    }

    /// Keep what the user wants for each app: for its next session, and to put it back on quit.
    fn remember_volumes(&mut self) {
        let engine = self.active();
        for a in &self.apps {
            let saved = self.saved_apps.get(&a.name).map(|v| v.0);
            self.saved_apps.insert(a.name.clone(), (volume_to_save(a.volume, engine && a.on_engine, saved), a.muted));
        }
        DUCKED.store(self.duck_applied < 0.999 || self.gain > 1.0, std::sync::atomic::Ordering::SeqCst);
        if let Ok(mut v) = DUCK_ORIG.lock() {
            *v = self.apps.iter().map(|a| (a.pids.clone(), session_level(a.volume, 1.0, false), a.muted)).collect();
        }
    }

    fn settings_path() -> Option<std::path::PathBuf> {
        Some(std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("SysSound").join("settings.txt"))
    }

    // Plain key=value lines; written only when something changed.
    fn save_settings(&mut self) {
        if std::env::var("EFRAME_SCREENSHOT_TO").is_ok() {
            return;
        }
        let b = |v: bool| v as u8;
        let mut t = format!(
            "engine_on={}\nlock_output={}\nshell_icon={}\neq_gain={}\npreset={}\ndirty={}\n",
            b(self.engine_on), b(self.lock_output), b(self.shell_icon),
            self.eq_gain.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","),
            self.presets[self.eq_selected_preset].0.replace('\n', " "), b(self.dirty),
        );
        if let Some(p) = &self.pinned {
            t += &format!("pinned={p}\n");
        }
        t += &format!("fx={}\neq_q={}\n", self.fx.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","), self.eq_q.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(","));
        t += &format!("balance={}\nmono={}\nduck={},{}\n", self.balance, b(self.mono), b(self.duck_on), self.duck_level);
        for (n, v) in &self.duck_prio {
            t += &format!("duck_prio={}|{}\n", n.replace(['|', '\n'], " "), b(*v));
        }
        t += &format!("auto_switch={}\nlang={}\n", b(self.auto_switch), LANG.load(std::sync::atomic::Ordering::Relaxed));
        for (n, (v, m)) in self.saved_apps.iter().filter(|(n, _)| remember(n)) {
            t += &format!("app={}|{}|{}\n", n.replace(['|', '\n'], " "), v, b(*m));
        }
        if t == self.last_saved {
            return;
        }
        if let Some(p) = Self::settings_path() {
            let _ = std::fs::create_dir_all(p.parent().unwrap());
            if std::fs::write(p, &t).is_ok() {
                self.last_saved = t;
            }
        }
    }

    fn load_settings(&mut self) {
        let txt = Self::settings_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
        for l in txt.lines() {
            let Some((k, v)) = l.split_once('=') else { continue };
            let on = v == "1";
            match k {
                "fx" => {
                    if let Some(g) = parse_floats(v, 0.0, 10.0) {
                        self.fx = g;
                    }
                }
                "eq_q" => {
                    if let Some(g) = parse_floats(v, 0.3, 6.0) {
                        self.eq_q = g;
                    }
                }
                "engine_on" => self.engine_on = on,
                "lock_output" => self.lock_output = on,
                "shell_icon" => self.shell_icon = on,
                "dirty" => self.dirty = on,
                "pinned" => self.pinned = Some(v.to_string()),
                "auto_switch" => self.auto_switch = on,
                "balance" => self.balance = v.parse::<f32>().unwrap_or(0.0).clamp(-10.0, 10.0),
                "mono" => self.mono = on,
                "duck" => {
                    if let Some((a, l)) = v.split_once(',') {
                        self.duck_on = a == "1";
                        self.duck_level = l.parse::<f32>().unwrap_or(0.35).clamp(0.1, 0.9);
                    }
                }
                "duck_prio" => {
                    if let Some((n, f)) = v.split_once('|') {
                        self.duck_prio.insert(n.to_string(), f == "1");
                    }
                }
                "lang" => LANG.store(if v == "1" { 1 } else { 0 }, std::sync::atomic::Ordering::Relaxed),
                "preset" => {
                    if let Some(i) = self.presets.iter().position(|p| p.0 == v) {
                        self.eq_selected_preset = i;
                    }
                }
                "eq_gain" => {
                    if let Some(g) = parse_floats(v, -12.0, 12.0) {
                        self.eq_gain = g;
                    }
                }
                "app" => {
                    let p: Vec<&str> = v.split('|').collect();
                    if let (3, Ok(vol), true) = (p.len(), p.get(1).unwrap_or(&"").parse::<f32>(), remember(p[0])) {
                        self.saved_apps.insert(p[0].to_string(), (vol.clamp(0.0, 150.0), p[2] == "1"));
                    }
                }
                _ => {}
            }
        }
    }

    // Per-app level L = volume/100 (up to 1.5). Windows sessions cap at 1.0, so sessions get L/G
    // and the engine multiplies everything by G = max(1, largest L): net result is exactly L.
    fn apply_volumes(&mut self) {
        // Above 100 % only works through the engine (virtual device) and only for apps playing on it.
        let engine = self.active();
        self.apps.iter_mut().for_each(|a| {
            if !engine || !a.on_engine {
                a.volume = a.volume.min(100.0);
            }
        });
        self.gain = if engine { engine_gain(self.apps.iter().filter(|a| a.on_engine).map(|a| a.volume / 100.0)) } else { 1.0 };
        for a in &self.apps {
            let base = session_level(a.volume, self.gain, a.on_engine);
            let f = if self.is_prio(&a.name) { 1.0 } else { self.duck_gain };
            sys::set_app(&a.pids, base * f, a.muted);
        }
        self.duck_applied = self.duck_gain;
        self.remember_volumes();
    }

    fn push_params(&self) {
        if let Some(e) = &self.engine {
            let mut p = Params {
                gains: self.eq_gain,
                q: self.eq_q,
                bass: self.fx[0],
                surround: self.fx[1],
                clarity: self.fx[2],
                comp: self.fx[3],
                limiter: self.fx[4] > 0.0,
                mute: self.mute_all,
                balance: self.balance / 10.0,
                mono: self.mono,
                ambience: self.fx[5],
                gain: self.gain,
            };
            // Test: 2 s without the effect, then 2 s with it; everything else neutral.
            if let Some((k, t0, _)) = &self.fx_test {
                let on = t0.elapsed().as_secs_f32() >= 2.0;
                p = Params { gain: if *k == 4 { 2.0 } else { 1.0 }, ..Default::default() };
                let lv = if on { 8.0 } else { 0.0 };
                match k {
                    0 => p.bass = lv,
                    1 => p.surround = lv,
                    2 => p.clarity = lv,
                    3 => p.comp = lv,
                    4 => p.limiter = on,
                    _ => p.ambience = lv,
                }
            }
            p.mute = self.mute_all;
            *e.params.lock().unwrap() = p;
        }
    }

    /// Apply the global mute flag: tray icon (grey + no-entry sign), menu text, output-device mute when no engine.
    fn sync_mute(&mut self) {
        use std::sync::atomic::Ordering::SeqCst;
        let m = MUTE_ALL.load(SeqCst);
        if m != self.mute_all {
            self.mute_all = m;
            toast(if m { tr("Tout le son est coupé", "All sound muted") } else { tr("Son rétabli", "Sound restored") });
            if let Some((t, _, mi)) = &self.tray {
                let rgba = if m { crate::icon::icon_rgba_muted(32) } else { crate::icon::icon_rgba(32) };
                if let Ok(ic) = tray_icon::Icon::from_rgba(rgba, 32, 32) {
                    let _ = t.set_icon(Some(ic));
                }
                let _ = t.set_tooltip(Some(if m { tr("SysSound — son coupé", "SysSound — muted") } else { "SysSound" }));
                mi.set_text(if m { tr("Rétablir le son", "Restore sound") } else { tr("Couper tout le son", "Mute all sound") });
            }
        }
        // Without the engine the only way to silence everything is the output device itself.
        if (self.mute_all && !self.active()) != self.ep_mute {
            self.sync_endpoint_mute();
        }
    }

    /// Also run on every refresh: the default output may have changed while muted.
    fn sync_endpoint_mute(&mut self) {
        self.ep_mute = self.mute_all && !self.active();
        let want = if self.ep_mute {
            // the default output, or the one about to become it while the virtual device still is
            sys::default_id().filter(|d| self.virt.as_ref().map(|v| &v.id) != Some(d)).or(self.pinned.clone())
        } else {
            None
        };
        let Ok(mut v) = EP_MUTED.lock() else { return };
        let before = v.clone();
        v.retain(|id| Some(id) == want.as_ref() || !sys::set_endpoint_mute(id, false));
        if let Some(w) = want {
            if !v.contains(&w) && sys::set_endpoint_mute(&w, true) {
                v.push(w);
            }
        }
        if *v != before {
            sys::set_guard_muted(&v);
        }
    }

    /// Voice apps (chat / calls) are "priority" by default; the user can change it per app.
    fn is_prio(&self, name: &str) -> bool {
        self.duck_prio.get(name).copied().unwrap_or_else(|| {
            let n = name.to_lowercase();
            ["discord", "teams", "zoom", "skype", "slack", "webex", "telegram", "whatsapp"].iter().any(|k| n.contains(k))
        })
    }

    /// Auto ducking: while a priority app makes sound, the other apps go down to `duck_level`
    /// (fast attack, slow release, 1.5 s hold so that pauses between words do not pump the music).
    fn update_duck(&mut self) {
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.last_duck).as_secs_f32();
        if dt < 0.1 {
            return;
        }
        self.last_duck = now;
        let mut target = 1.0;
        if self.duck_on && self.apps.iter().any(|a| self.is_prio(&a.name)) {
            let peaks = sys::session_peaks();
            let talking = self.apps.iter().any(|a| self.is_prio(&a.name) && !a.muted && peaks.iter().any(|(p, v)| a.pids.contains(p) && *v > 0.02));
            if talking {
                self.duck_hold = now + std::time::Duration::from_millis(1500);
            }
            if now < self.duck_hold {
                target = self.duck_level;
            }
        }
        let old = self.duck_gain;
        self.duck_gain = duck_step(old, target, dt);
        if (self.duck_gain - old).abs() > 1e-4 || (self.duck_gain < 1.0 && self.duck_applied != self.duck_gain) {
            self.apply_volumes();
        }
    }

    fn update_spectrum(&mut self, ctx: &egui::Context) {
        // the hover mini window shows the spectrum too, even while the main window is hidden in the tray
        let fly_open = FLY.lock().map(|f| f.open).unwrap_or(false);
        let live = self.active() && (!self.ghosted || fly_open);
        crate::engine::SPEC_ON.store(live, std::sync::atomic::Ordering::Relaxed);
        let new = match (&self.engine, live) {
            (Some(e), true) => {
                let (sr, samples) = match e.tap.lock() {
                    Ok(t) => (t.0, t.1.iter().copied().collect::<Vec<f32>>()),
                    Err(_) => (0.0, vec![]),
                };
                crate::engine::spectrum(&samples, sr, 32)
            }
            _ => vec![0.0; 32],
        };
        for (o, n) in self.spec.iter_mut().zip(new) {
            *o = n.max(*o * 0.88);
        }
        if live && (self.panel == Panel::Dashboard || fly_open) {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let msg = TOAST.lock().ok().and_then(|t| t.as_ref().filter(|(_, at)| at.elapsed().as_secs_f32() < 3.5).map(|(m, _)| m.clone()));
        let Some(msg) = msg else { return };
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        let ppp = ctx.pixels_per_point();
        let (r, b) = sys::work_area();
        let (w, h) = (300.0, 44.0);
        let bgc = layouts::pal().bg;
        let builder = egui::ViewportBuilder::default()
            .with_title("SysSound notice")
            .with_inner_size([w, h])
            .with_position(egui::pos2(r as f32 / ppp - w - 12.0, b as f32 / ppp - h - 12.0))
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_mouse_passthrough(true);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("toast"), builder, |tc, _| {
            egui::CentralPanel::default().frame(egui::Frame::default().fill(bgc).inner_margin(12.0)).show(tc, |ui| {
                ui.label(egui::RichText::new(&msg).size(13.0).color(egui::Color32::from_rgb(230, 230, 240)));
            });
        });
    }

    /// "Replacement desktop" setting: a status item in the bar (volume, click = quick panel) and the `syssound://` link behind it.
    fn shell_integration(&mut self, ctx: &egui::Context) {
        if !self.shell_icon {
            if !self.pear_text.is_empty() {
                self.pear_text.clear();
                sys::remove_pear_item();
            }
            return;
        }
        if !self.url_registered {
            self.url_registered = true;
            std::thread::spawn(sys::register_url_scheme);
        }
        if sys::take_flyout_request() {
            let (x, y) = sys::cursor();
            if let Ok(mut f) = FLY.lock() {
                f.open = true;
                f.pos = (x as f32, y as f32);
                f.left_at = None;
                f.seen = Some(std::time::Instant::now() + std::time::Duration::from_secs(6)); // time to move the pointer onto it
            }
            ctx.request_repaint();
        }
        let text = if MUTE_ALL.load(std::sync::atomic::Ordering::SeqCst) { "🔇".to_string() } else { format!("🔊 {}%", (self.master_volume * 100.0).round()) };
        if text != self.pear_text {
            sys::write_pear_item(&text);
            self.pear_text = text;
        }
    }

    fn poll_audio(&mut self, ctx: &egui::Context) {
        // Hidden in the tray: 2 updates/s are enough (flyout, toast and tray events wake the loop themselves).
        ctx.request_repaint_after(std::time::Duration::from_millis(if self.ghosted && self.fx_test.is_none() && self.start_hidden.is_none() && !self.duck_on { 500 } else { 100 }));
        self.ghosted = sys::is_ghost(); // also true/false when another process showed the window
        self.shell_integration(ctx);
        if self.ghosted && self.last_trim.elapsed().as_secs() >= 30 {
            self.last_trim = std::time::Instant::now();
            sys::trim_memory();
        }
        // Session/device enumeration is the main idle cost: every 3 s while hidden, 1 s when someone may be looking.
        let looking = !self.ghosted || FLY.lock().map(|f| f.open).unwrap_or(true);
        if !std::mem::replace(&mut self.painted, true) {
            ctx.request_repaint(); // first frame: draw it, scan on the next one
        } else if self.last_refresh.elapsed().as_millis() > if looking { 1000 } else { 3000 } && !ctx.input(|i| i.pointer.any_down()) {
            self.refresh();
        }
    }

    fn dashboard(&mut self, ctx: &egui::Context) {
        let m = egui::Margin { left: 6.0, right: 14.0, top: 4.0, bottom: 4.0 };
        egui::CentralPanel::default().frame(egui::Frame::none().fill(layouts::pal().bg).inner_margin(m)).show(ctx, |ui| {
            self.view_h = ui.available_height();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| self.layout_fx(ui));
        });
    }


}


#[cfg(test)]
mod tests {
    use super::{content_height, default_to_set, duck_step, engine_gain, parse_floats, remember, session_level, volume_to_save, wanted_volume};

    #[test]
    fn boost_is_split_between_the_engine_and_the_session() {
        let g = engine_gain([1.0, 1.5, 0.4].into_iter());
        assert_eq!(g, 1.5);
        assert_eq!(engine_gain(std::iter::empty()), 1.0);
        assert_eq!(engine_gain([0.3, 0.8].into_iter()), 1.0); // never attenuates globally
        assert_eq!(session_level(150.0, g, true), 1.0);
        assert!((session_level(100.0, g, true) * g - 1.0).abs() < 1e-6, "net level must stay the wanted one");
        assert_eq!(session_level(150.0, g, false), 1.0); // an app off the engine cannot exceed 100 %
        assert_eq!(session_level(0.0, g, true), 0.0);
    }

    #[test]
    fn settings_lists_are_validated_and_clamped() {
        assert_eq!(parse_floats::<3>("1,2,3", 0.0, 10.0), Some([1.0, 2.0, 3.0]));
        assert_eq!(parse_floats::<3>("-5, 20 ,3", 0.0, 10.0), Some([0.0, 10.0, 3.0]));
        assert_eq!(parse_floats::<3>("1,2", 0.0, 10.0), None);
        assert_eq!(parse_floats::<3>("1,2,3,4", 0.0, 10.0), None);
        assert_eq!(parse_floats::<2>("1,abc", 0.0, 10.0), None);
        assert_eq!(parse_floats::<2>("1,NaN", 0.0, 10.0), None);
        assert_eq!(parse_floats::<2>("", 0.0, 10.0), None);
    }

    #[test]
    fn mini_window_height_follows_its_content_not_the_window() {
        let ctx = eframe::egui::Context::default();
        let input = eframe::egui::RawInput { screen_rect: Some(eframe::egui::Rect::from_min_size(Default::default(), eframe::egui::vec2(330.0, 700.0))), ..Default::default() };
        let mut h = 0.0;
        let _ = ctx.run(input, |ctx| {
            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                h = content_height(ui, |ui| {
                    ui.allocate_space(eframe::egui::vec2(100.0, 120.0));
                });
            });
        });
        assert!((h - 120.0).abs() < 1.0, "{h}");
    }

    #[test]
    fn a_new_app_is_not_boosted_by_the_others() {
        assert_eq!(wanted_volume(1.0, 1.5, 0.35, true, None), 100.0); // never seen: its own volume
        assert_eq!(wanted_volume(1.0, 1.5, 1.0, true, Some(40.0)), 40.0); // known: the remembered one
        assert!((wanted_volume(1.0 / 1.5, 1.5, 1.0, false, Some(40.0)) - 100.0).abs() < 1e-3); // already set by us
        assert!((wanted_volume(0.35, 1.0, 0.35, false, None) - 100.0).abs() < 1e-3); // ducked
    }

    #[test]
    fn switching_off_keeps_the_boost_for_later() {
        assert_eq!(volume_to_save(100.0, false, Some(150.0)), 150.0);
        assert_eq!(volume_to_save(60.0, false, Some(150.0)), 60.0); // the user moved it
        assert_eq!(volume_to_save(100.0, true, Some(150.0)), 100.0);
        assert_eq!(volume_to_save(80.0, false, None), 80.0);
    }

    #[test]
    fn default_output_follows_the_engine_without_the_lock() {
        let f = |active, changed, lock, cur| default_to_set(active, changed, lock, cur, Some("cable"), Some("real"));
        assert_eq!(f(true, true, false, "real"), Some("cable")); // engine starts
        assert_eq!(f(false, true, false, "cable"), Some("real")); // engine stops or fails: never stay silent
        assert_eq!(f(false, true, false, "other"), None); // picked in Windows
        assert_eq!(f(true, false, false, "other"), None);
        assert_eq!(f(true, false, true, "other"), Some("cable")); // locked
        assert_eq!(f(false, false, true, "real"), None);
    }

    #[test]
    fn only_real_apps_are_remembered() {
        assert!(remember("Firefox") && remember("Discord"));
        assert!(!remember("PID 10008"));
        assert!(!remember("Syssound") && !remember("Syssound-7b77cab91c37f2b3"));
    }

    #[test]
    fn ducking_attacks_fast_and_releases_slowly_back_to_exactly_one() {
        let mut g = 1.0;
        for _ in 0..4 { g = duck_step(g, 0.35, 0.1); } // 0.4 s of talking
        assert!((g - 0.35).abs() < 1e-6, "attack: {g}");
        for _ in 0..5 { g = duck_step(g, 1.0, 0.1); } // 0.5 s later: still partly ducked
        assert!(g > 0.35 && g < 0.9, "release: {g}");
        for _ in 0..30 { g = duck_step(g, 1.0, 0.1); }
        assert_eq!(g, 1.0);
    }
}
