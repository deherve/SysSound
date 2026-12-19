#![windows_subsystem = "windows"] // no console window at launch
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(pos) = args.iter().position(|a| a == "--guard") {
        if let Some(pid) = args.get(pos + 1).and_then(|p| p.parse().ok()) {
            sys::run_guard(pid);
        }
        return;
    }
    // restart: wait for the old instance to be gone; the pause lets its guard finish before we reclaim the output
    if let Some(pid) = args.iter().position(|a| a == "--wait").and_then(|i| args.get(i + 1)).and_then(|p| p.parse().ok()) {
        sys::wait_exit(pid);
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    // Screenshot builds (`--features shots`): `--screenshot out.png` renders one frame to a file and quits.
    #[cfg(feature = "shots")]
    if let Some(path) = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)) {
        std::env::set_var("EFRAME_SCREENSHOT_TO", path);
    }

    // One instance only: a second launch just brings the first window back.
    if std::env::var("EFRAME_SCREENSHOT_TO").is_err() && !sys::single_instance() {
        if args.iter().any(|a| a.starts_with("syssound:")) {
            sys::signal_flyout(); // the bar's status item: show the quick panel, not the window
        } else {
            sys::show_window();
        }
        return;
    }
    spawn_guard();

    // Drop a dedicated SysSound.ico into the app folder if missing.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let ico = dir.join("SysSound.ico");
            if !ico.exists() {
                let _ = icon::write_ico(&ico);
            }
        }
    }

    let shot = std::env::var("EFRAME_SCREENSHOT_TO").is_ok();
    // --tray (used by the Windows-startup entry): start hidden, only the tray icon
    let tray_start = !shot && args.iter().any(|a| a == "--tray");

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size(test_size().unwrap_or([1180.0, 760.0]))
        .with_min_inner_size([900.0, 600.0])
        .with_decorations(!shot)
        .with_icon(eframe::egui::IconData {
            rgba: icon::icon_rgba(64),
            width: 64,
            height: 64,
        });

    if tray_start {
        viewport = viewport.with_position([-32000.0, -32000.0]);
    }
    if shot {
        // Keep drawing without stealing focus, and stay behind other windows on Windows
        // (a covered window still draws there; elsewhere we don't lower it).
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(eframe::egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "SysSound",
        native_options,
        Box::new(move |cc| {
            let mut a = app::App::default();
            a.start_hidden = tray_start.then_some(0);
            if !shot {
                a.init_tray(&cc.egui_ctx);
            }
            Ok(Box::new(a))
        }),
    )
    .expect("failed to run SysSound");
}

mod app;
mod sys;
mod engine;
mod presets;
mod icon;
mod i18n;
mod update;
// Tiny companion process that restores the real output if this one dies while the engine is on.
fn spawn_guard() {
    use std::os::windows::process::CommandExt;
    if std::env::var("EFRAME_SCREENSHOT_TO").is_ok() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        // CREATE_NO_WINDOW | DETACHED_PROCESS
        let _ = std::process::Command::new(exe).args(["--guard", &std::process::id().to_string()]).creation_flags(0x0800_0000 | 0x0000_0008).spawn();
    }
}

/// SYSSOUND_SIZE=900x600 opens the window at that size (layout checks with --screenshot, `shots` builds only).
#[cfg(not(feature = "shots"))]
fn test_size() -> Option<[f32; 2]> {
    None
}

#[cfg(feature = "shots")]
fn test_size() -> Option<[f32; 2]> {
    let v = std::env::var("SYSSOUND_SIZE").ok()?;
    let (w, h) = v.split_once('x')?;
    Some([w.parse().ok()?, h.parse().ok()?])
}
