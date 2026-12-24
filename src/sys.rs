#![allow(non_snake_case)]
//! Windows audio access: per-app sessions, output devices, default-device pinning.
use windows_core::{interface, IUnknown, IUnknown_Vtbl, Interface};
use windows::core::{GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{BOOL, CloseHandle};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

pub struct Session {
    /// every process of the app (Discord, Chrome... run several, each with its own session): one row, all of them controlled together
    pub pids: Vec<u32>,
    pub name: String,
    pub volume: f32,
    pub muted: bool,
    pub peak: f32,
    /// true when the app plays on the default device (the engine's): only then can it be boosted above 100 %
    pub on_default: bool,
}

pub struct Device {
    pub id: String,
    pub name: String,
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn m0(&self) -> HRESULT;
    fn m1(&self) -> HRESULT;
    fn m2(&self) -> HRESULT;
    fn m3(&self) -> HRESULT;
    fn m4(&self) -> HRESULT;
    fn m5(&self) -> HRESULT;
    fn m6(&self) -> HRESULT;
    fn m7(&self) -> HRESULT;
    fn m8(&self) -> HRESULT;
    fn m9(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}

const CLSID_POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub fn init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
}

thread_local! {
    static ENUM: std::cell::OnceCell<std::mem::ManuallyDrop<IMMDeviceEnumerator>> = const { std::cell::OnceCell::new() };
}

/// The device enumerator, created once per thread (creating it cost most of every session/device query).
/// COM objects belong to their thread's apartment; this one is never released, so a thread ending cannot touch COM after CoUninitialize.
fn enumerator() -> Option<IMMDeviceEnumerator> {
    ENUM.with(|c| {
        if c.get().is_none() {
            let e: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()? };
            let _ = c.set(std::mem::ManuallyDrop::new(e));
        }
        c.get().map(|e| (**e).clone())
    })
}

fn dev_id(d: &IMMDevice) -> Option<String> {
    unsafe {
        let p = d.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _)); // ours to free; called ~10 times per refresh
        s
    }
}

pub fn default_id() -> Option<String> {
    unsafe { dev_id(&enumerator()?.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?) }
}

fn friendly_name(d: &IMMDevice) -> Option<String> {
    // PKEY_Device_FriendlyName {a45c254e-df1c-4efd-8020-67d146a850e0}, 14
    let key = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    unsafe {
        let store = d.OpenPropertyStore(STGM_READ).ok()?;
        let pv = store.GetValue(&key).ok()?;
        Some(pv.to_string())
    }
}

pub fn devices() -> Vec<Device> {
    let Some(e) = enumerator() else { return vec![] };
    unsafe {
        let Ok(c) = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return vec![] };
        (0..c.GetCount().unwrap_or(0))
            .filter_map(|i| c.Item(i).ok())
            .filter_map(|d| Some(Device { id: dev_id(&d)?, name: friendly_name(&d).unwrap_or_default() }))
            .collect()
    }
}

pub fn set_default(id: &str) -> bool {
    let w: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let Ok(p) = CoCreateInstance::<_, IPolicyConfig>(&CLSID_POLICY, None, CLSCTX_ALL) else { return false };
        (0..3).all(|role| p.SetDefaultEndpoint(PCWSTR(w.as_ptr()), role).is_ok())
    }
}

fn endpoint_volume() -> Option<IAudioEndpointVolume> {
    unsafe {
        let d = enumerator()?.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

pub fn master() -> f32 {
    endpoint_volume().and_then(|v| unsafe { v.GetMasterVolumeLevelScalar().ok() }).unwrap_or(0.0)
}

/// Mute / unmute one output device (used for "mute all" when the engine is not running). False when it is not reachable (unplugged).
pub fn set_endpoint_mute(id: &str, m: bool) -> bool {
    let w: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    let Some(e) = enumerator() else { return false };
    unsafe {
        e.GetDevice(PCWSTR(w.as_ptr()))
            .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None))
            .and_then(|v| v.SetMute(m, std::ptr::null()))
            .is_ok()
    }
}

pub fn set_master(v: f32) {
    if let Some(e) = endpoint_volume() {
        unsafe { let _ = e.SetMasterVolumeLevelScalar(v, std::ptr::null()); }
    }
}

fn proc_name(pid: u32) -> String {
    if pid == 0 {
        return "Sons système".into();
    }
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return format!("PID {pid}") };
        let mut buf = [0u16; 520];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(h);
        if !ok { return format!("PID {pid}"); }
        let s = String::from_utf16_lossy(&buf[..n as usize]);
        let f = s.rsplit('\\').next().unwrap_or(&s);
        let f = f.strip_suffix(".exe").unwrap_or(f);
        let mut c = f.chars();
        c.next().map(|x| x.to_uppercase().chain(c).collect()).unwrap_or_default()
    }
}

/// Visits the audio sessions of every active output device (an app can be set to any of them, e.g. Discord).
/// The flag tells whether the session is on the default device, i.e. the one the engine listens to
/// (only looked up when `need_default`: it costs a service call per device).
fn each_session(need_default: bool, mut f: impl FnMut(u32, &IAudioSessionControl2, bool)) {
    unsafe {
        let Some(e) = enumerator() else { return };
        let def = if need_default { default_id() } else { None };
        let Ok(devs) = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return };
        for i in 0..devs.GetCount().unwrap_or(0) {
            let Ok(d) = devs.Item(i) else { continue };
            let is_def = need_default && dev_id(&d) == def;
            let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(en) = m.GetSessionEnumerator() else { continue };
            for k in 0..en.GetCount().unwrap_or(0) {
                if let Ok(c) = en.GetSession(k).and_then(|s| s.cast::<IAudioSessionControl2>()) {
                    let pid = c.GetProcessId().unwrap_or(0);
                    f(pid, &c, is_def);
                }
            }
        }
    }
}

pub fn sessions() -> Vec<Session> {
    let mut out: Vec<Session> = vec![];
    let own = std::process::id();
    each_session(true, |pid, c, is_def| unsafe {
        if pid == own { return; } // SysSound's own output stream is not an app to mix (or duck)
        if c.GetState().map(|s| s == AudioSessionStateExpired).unwrap_or(true) { return; }
        let Ok(v) = c.cast::<ISimpleAudioVolume>() else { return };
        let peak = c.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0);
        let name = proc_name(pid);
        if let Some(s) = out.iter_mut().find(|s| s.name == name) {
            if !s.pids.contains(&pid) {
                s.pids.push(pid);
            }
            s.peak = s.peak.max(peak); // several sessions / processes of one app share one row
            if is_def && !s.on_default {
                // the default device's session is the one the engine and the volume slider follow
                s.on_default = true;
                s.volume = v.GetMasterVolume().unwrap_or(1.0);
                s.muted = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            }
            return;
        }
        out.push(Session {
            pids: vec![pid],
            name,
            volume: v.GetMasterVolume().unwrap_or(1.0),
            muted: v.GetMute().map(|b| b.as_bool()).unwrap_or(false),
            peak,
            on_default: is_def,
        });
    });
    out
}

/// (pid, peak 0..1) of every playing session, without the slower name lookup: polled at 10 Hz by the ducking detector.
pub fn session_peaks() -> Vec<(u32, f32)> {
    let mut out: Vec<(u32, f32)> = vec![];
    each_session(false, |pid, c, _| unsafe {
        let peak = c.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0);
        match out.iter_mut().find(|s| s.0 == pid) {
            Some(s) => s.1 = s.1.max(peak),
            None => out.push((pid, peak)),
        }
    });
    out
}

/// Names (as shown in the mixer: "Discord") of the known voice/chat apps that are running, whether or not they play sound.
/// Windows only creates an audio session when an app actually plays something, so an idle Discord has none.
pub fn running_voice_apps() -> Vec<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut out: Vec<String> = vec![];
    unsafe {
        let Ok(h) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(h, &mut e).is_ok();
        while ok {
            let n = String::from_utf16_lossy(&e.szExeFile).trim_end_matches(' ').to_string();
            let base = n.strip_suffix(".exe").unwrap_or(&n).to_string();
            let l = base.to_lowercase();
            if ["discord", "teams", "ms-teams", "zoom", "skype", "slack", "webex", "telegram", "whatsapp"].iter().any(|k| l == *k) {
                let mut c = base.chars();
                let name: String = c.next().map(|x| x.to_uppercase().chain(c).collect()).unwrap_or_default();
                if !out.contains(&name) {
                    out.push(name);
                }
            }
            ok = Process32NextW(h, &mut e).is_ok();
        }
        let _ = CloseHandle(h);
    }
    out
}

pub fn set_app(pids: &[u32], volume: f32, muted: bool) {
    each_session(false, |p, c, _| unsafe {
        if pids.contains(&p) {
            if let Ok(v) = c.cast::<ISimpleAudioVolume>() {
                let _ = v.SetMasterVolume(volume, std::ptr::null());
                let _ = v.SetMute(BOOL::from(muted), std::ptr::null());
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn pear_item_is_valid_json_and_only_written_when_pearui_exists() {
        let root = std::env::current_exe().unwrap().parent().unwrap().join("syssound-pear-test"); // temp may be closed to a process started from a restricted folder
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var("LOCALAPPDATA", &root);
        super::write_pear_item("x");
        assert!(!root.join("PearUI").exists(), "no PearUI folder: nothing written");
        std::fs::create_dir_all(root.join("PearUI")).unwrap();
        super::write_pear_item("\u{1F50A} 64%");
        let f = root.join("PearUI").join("widgets").join("syssound.json");
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(s.contains("\"text\":\"\u{1F50A} 64%\"") && s.contains("syssound://flyout"));
        super::remove_pear_item();
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn guard_file_keeps_the_muted_devices() {
        let ids = vec!["{0.0}.{a}".to_string(), "{0.0}.{b}".to_string()];
        let t = super::with_muted("1\nvirt\nreal\n\n", &ids);
        assert_eq!(t, "1\nvirt\nreal\n{0.0}.{a}|{0.0}.{b}\n");
        assert_eq!(super::muted_in(&t), ids);
        assert!(super::muted_in(&super::with_muted(&t, &[])).is_empty());
        assert_eq!(super::with_muted("", &ids[..1]), "\n\n\n{0.0}.{a}\n");
        assert!(super::muted_in("1\nvirt\nreal\n1\n").is_empty(), "old format");
    }

    #[test]
    fn flyout_signal_is_taken_once() {
        assert!(!super::take_flyout_request());
        super::signal_flyout();
        assert!(super::take_flyout_request());
        assert!(!super::take_flyout_request());
    }

    #[test]
    fn a_device_is_muted_by_its_id() {
        super::init();
        assert!(!super::set_endpoint_mute("no such device", false));
        let (Some(id), Some(v)) = (super::default_id(), super::endpoint_volume()) else { return };
        let now = unsafe { v.GetMute() }.unwrap().as_bool();
        assert!(super::set_endpoint_mute(&id, now)); // same state again: nothing audible
    }

    #[test]
    fn app_volume_roundtrip() {
        super::init();
        let s = super::sessions();
        let Some(f) = s.first() else { return };
        let (pids, old, m) = (f.pids.clone(), f.volume, f.muted);
        super::set_app(&pids, 0.5, m);
        let now = super::sessions().into_iter().find(|x| x.pids == pids).unwrap().volume;
        super::set_app(&pids, old, m);
        assert!((now - 0.5).abs() < 0.01, "got {now}");
    }
}

/// Virtual output devices we can route through (VB-Cable, Voicemeeter...).
pub fn is_virtual(name: &str) -> bool {
    let n = name.to_lowercase();
    ["cable input", "voicemeeter input", "virtual"].iter().any(|k| n.contains(k))
}
#[cfg(test)]
#[test]
fn list_devices() {
    init();
    let def = default_id(); for d in devices() { println!("DEV {} virt={} default={}", d.name, is_virtual(&d.name), Some(&d.id) == def.as_ref()); }
}

static SAVED_POS: std::sync::Mutex<Option<(i32, i32)>> = std::sync::Mutex::new(None);

fn main_window() -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    let t: Vec<u16> = "SysSound".encode_utf16().chain(Some(0)).collect();
    unsafe { FindWindowW(PCWSTR::null(), PCWSTR(t.as_ptr())).ok() }
}

// Extended styles that make the window invisible to the user without really hiding it.
// A truly hidden window gets no redraws, so the tray hover panel and tray menu would freeze.
fn ghost_style() -> isize {
    use windows::Win32::UI::WindowsAndMessaging::*;
    (WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0) as isize
}

// --- replacement desktops (PearUI...), all behind the "Replacement desktop" setting ---

/// `syssound://flyout` (clicked on the bar's status item) starts a second process: it only tells the first one, through this event.
fn flyout_event() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::Foundation::HANDLE;
    static H: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    let v = *H.get_or_init(|| {
        let name: Vec<u16> = r"Local\SysSound.Flyout".encode_utf16().chain(Some(0)).collect();
        unsafe { windows::Win32::System::Threading::CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }.map(|h| h.0 as isize).unwrap_or(0)
    });
    (v != 0).then(|| HANDLE(v as *mut std::ffi::c_void))
}

pub fn signal_flyout() {
    if let Some(h) = flyout_event() {
        unsafe { let _ = windows::Win32::System::Threading::SetEvent(h); }
    }
}

/// True once per `signal_flyout` (also creates the event, so a signal sent before the first poll is kept).
pub fn take_flyout_request() -> bool {
    use windows::Win32::Foundation::WAIT_OBJECT_0;
    flyout_event().is_some_and(|h| unsafe { windows::Win32::System::Threading::WaitForSingleObject(h, 0) } == WAIT_OBJECT_0)
}

pub fn cursor() -> (i32, i32) {
    use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};
    let mut p = POINT::default();
    unsafe { let _ = GetCursorPos(&mut p); }
    (p.x, p.y)
}

/// Per-user `syssound://` links open this exe (PearUI only accepts links as the click action of a status item).
pub fn register_url_scheme() {
    use std::os::windows::process::CommandExt;
    let Ok(exe) = std::env::current_exe() else { return };
    let cmd = format!("\"{}\" \"%1\"", exe.display());
    for args in [
        vec![r"HKCU\Software\Classes\syssound", "/ve", "/d", "URL:SysSound", "/f"],
        vec![r"HKCU\Software\Classes\syssound", "/v", "URL Protocol", "/d", "", "/f"],
        vec![r"HKCU\Software\Classes\syssound\shell\open\command", "/ve", "/d", cmd.as_str(), "/f"],
    ] {
        let _ = std::process::Command::new("reg").arg("add").args(args).creation_flags(0x0800_0000).status();
    }
}

/// PearUI status item file (`%LOCALAPPDATA%\PearUI\widgets`), written only when PearUI is installed.
fn pear_item_path() -> Option<std::path::PathBuf> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("PearUI");
    dir.is_dir().then(|| dir.join("widgets").join("syssound.json"))
}

pub fn write_pear_item(text: &str) {
    let Some(p) = pear_item_path() else { return };
    let json = format!("{{\"id\":\"syssound\",\"text\":\"{text}\",\"tooltip\":\"SysSound\",\"status\":\"ok\",\"onClickCommand\":\"syssound://flyout\"}}");
    let tmp = p.with_extension("tmp");
    if std::fs::create_dir_all(p.parent().unwrap()).is_ok() && std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

pub fn remove_pear_item() {
    if let Some(p) = pear_item_path() {
        let _ = std::fs::remove_file(p);
    }
}

/// "Hide" the main window: fully transparent, click-through, off-screen, no taskbar button.
pub fn hide_window() {
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let Some(h) = main_window() else { return };
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_ok() && r.left > -30000 {
            *SAVED_POS.lock().unwrap() = Some((r.left, r.top));
        }
        // Hide/show around the style change: the taskbar only drops the button when the window is re-shown as a tool window.
        let _ = ShowWindow(h, SW_HIDE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | ghost_style());
        let _ = SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA);
        let _ = SetWindowPos(h, None, -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
}

/// True while the main window is in its "hidden in the tray" state (see `hide_window`).
pub fn is_ghost() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let Some(h) = main_window() else { return false };
    unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) & ghost_style() == ghost_style() }
}

/// Give unused memory back to Windows (working set trim); used while the window is hidden.
pub fn trim_memory() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Bring the main window back (works even while it is hidden or minimised).
pub fn show_window() {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let Some(h) = main_window() else { return };
    unsafe {
        let _ = ShowWindow(h, SW_HIDE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) & !ghost_style());
        let (x, y) = SAVED_POS.lock().unwrap().take().unwrap_or((100, 100));
        let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        let _ = ShowWindow(h, SW_SHOW);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
}

// Manuel : remet « Haut-parleurs (Realtek) » par défaut si SysSound a été tué sans passer par Quitter.
#[cfg(test)]
#[test]
#[ignore]
fn restore_realtek() {
    init();
    let d = devices().into_iter().find(|d| d.name.contains("Realtek")).expect("Realtek introuvable");
    assert!(set_default(&d.id));
}

/// Give the main window its taskbar / Alt+Tab icon (the exe has no icon resource). rgba = size x size.
pub fn set_window_icon(rgba: &[u8], size: i32) -> bool {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let Some(h) = main_window() else { return false };
    let mut bgra = rgba.to_vec();
    bgra.chunks_mut(4).for_each(|p| p.swap(0, 2));
    let and = vec![0u8; (size * size / 8) as usize];
    unsafe {
        let Ok(ic) = CreateIcon(None, size, size, 1, 32, and.as_ptr(), bgra.as_ptr()) else { return false };
        SendMessageW(h, WM_SETICON, WPARAM(1), LPARAM(ic.0 as isize)); // ICON_BIG
        SendMessageW(h, WM_SETICON, WPARAM(0), LPARAM(ic.0 as isize)); // ICON_SMALL
    }
    true
}

/// True for the first SysSound process; false if another one already runs (named mutex, kept for the process lifetime).
pub fn single_instance() -> bool {
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    let name: Vec<u16> = r"Local\SysSound.SingleInstance".encode_utf16().chain(Some(0)).collect();
    unsafe {
        let h = CreateMutexW(None, true, PCWSTR(name.as_ptr()));
        let dup = GetLastError() == ERROR_ALREADY_EXISTS;
        std::mem::forget(h); // never released: the OS frees it when the process dies
        !dup
    }
}

fn guard_path() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("APPDATA")?).join("SysSound").join("guard.txt"))
}

/// What the guard process must restore if the app dies: engine on or off, virtual device, real output, devices we muted.
pub fn write_guard(active: bool, virt: &str, restore: &str, muted: &[String]) {
    save_guard(format!("{}\n{virt}\n{restore}\n{}\n", active as u8, muted.join("|")));
}

fn save_guard(t: String) {
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
    let (Some(p), Ok(mut last)) = (guard_path(), LAST.lock()) else { return };
    if *last != t && std::fs::write(p, &t).is_ok() {
        *last = t;
    }
}

fn read_guard() -> String {
    guard_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default()
}

/// Devices listed as muted on the 4th line ("0" / "1" there come from versions before 0.2.1).
fn muted_in(txt: &str) -> Vec<String> {
    txt.lines().nth(3).unwrap_or("").split('|').filter(|s| s.len() > 1).map(String::from).collect()
}

fn with_muted(txt: &str, muted: &[String]) -> String {
    let l: Vec<&str> = txt.lines().chain(std::iter::repeat("")).take(3).collect();
    format!("{}\n{}\n", l.join("\n"), muted.join("|"))
}

/// Devices a previous run muted and could not give back.
pub fn guard_muted() -> Vec<String> {
    muted_in(&read_guard())
}

pub fn set_guard_muted(muted: &[String]) {
    save_guard(with_muted(&read_guard(), muted));
}

/// Guard process (`syssound --guard <pid>`): waits for the app to die, then, if the virtual device is still the
/// default, puts the real output back. Prevents the permanent silence after a crash or a kill.
/// Blocks until process `pid` has exited (max 10 s).
pub fn wait_exit(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, 10_000);
            let _ = CloseHandle(h);
        }
    }
}

pub fn run_guard(pid: u32) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return };
        WaitForSingleObject(h, INFINITE);
        let _ = CloseHandle(h);
    }
    remove_pear_item(); // killed from the Task Manager: the bar item would stay behind
    init();
    let txt = read_guard();
    let l: Vec<&str> = txt.lines().collect();
    if let [active, virt, restore, ..] = l[..] {
        if active == "1" && default_id().as_deref() == Some(virt) {
            set_default(restore);
        }
    }
    // the app died while it had muted an output device: don't leave the PC silent
    let mut muted = muted_in(&txt);
    if !muted.is_empty() {
        muted.retain(|id| !set_endpoint_mute(id, false));
        set_guard_muted(&muted);
    }
}

/// Bottom-right corner of the work area (screen minus taskbar), physical pixels.
pub fn work_area() -> (i32, i32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    if r.right <= 0 || r.bottom <= 0 { (1920, 1040) } else { (r.right, r.bottom) }
}

/// Open a web page in the default browser (fixed https URLs only).
pub fn open_url(url: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).creation_flags(0x0800_0000).spawn();
}

// Manuel : liste les sessions audio de CHAQUE sortie active (où est Discord ?). `cargo test all_sessions -- --ignored --nocapture`
#[cfg(test)]
#[test]
#[ignore]
fn all_sessions() {
    init();
    unsafe {
        let e = enumerator().unwrap();
        let c = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).unwrap();
        let (dm, dc) = (default_id(), e.GetDefaultAudioEndpoint(eRender, eCommunications).ok().and_then(|d| dev_id(&d)));
        for i in 0..c.GetCount().unwrap_or(0) {
            let d = c.Item(i).unwrap();
            let id = dev_id(&d).unwrap_or_default();
            println!("== {} [multimedia={} communications={}]", friendly_name(&d).unwrap_or_default(), Some(&id) == dm.as_ref(), Some(&id) == dc.as_ref());
            let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(en) = m.GetSessionEnumerator() else { continue };
            for k in 0..en.GetCount().unwrap_or(0) {
                if let Ok(s) = en.GetSession(k).and_then(|s| s.cast::<IAudioSessionControl2>()) {
                    let pid = s.GetProcessId().unwrap_or(0);
                    println!("   pid {pid} {} state={:?}", proc_name(pid), s.GetState().map(|x| x.0));
                }
            }
        }
    }
}

// Manuel : sessions telles que SysSound les voit (toutes sorties confondues). `cargo test seen_sessions -- --ignored --nocapture`
#[cfg(test)]
#[test]
#[ignore]
fn seen_sessions() {
    init();
    for s in sessions() {
        println!("SEEN {} pids={:?} vol={:.2} muted={} peak={:.2} on_default={}", s.name, s.pids, s.volume, s.muted, s.peak, s.on_default);
    }
}

// Manual: cost of the audio queries the UI repeats every second (or 10 times a second with ducking).
// `cargo test timing_probe -- --ignored --nocapture`
#[cfg(test)]
#[test]
#[ignore]
fn timing_probe() {
    init();
    let t = |name: &str, f: &mut dyn FnMut()| {
        f();
        let n = 50;
        let t0 = std::time::Instant::now();
        for _ in 0..n {
            f();
        }
        println!("{name}: {:.2} ms/call", t0.elapsed().as_secs_f64() * 1000.0 / n as f64);
    };
    t("sessions()", &mut || { let _ = sessions(); });
    t("session_peaks()", &mut || { let _ = session_peaks(); });
    t("running_voice_apps()", &mut || { let _ = running_voice_apps(); });
    t("devices()", &mut || { let _ = devices(); });
    t("default_id()", &mut || { let _ = default_id(); });
}
