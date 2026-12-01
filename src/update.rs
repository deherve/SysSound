//! Update check: asks GitHub for the latest release tag (through the curl.exe shipped with Windows 10+, no extra
//! dependency, nothing about the user is sent) and remembers a newer version. The user installs it from the release page.
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_URL: &str = "https://github.com/deherve/SysSound/releases/latest";
const API_URL: &str = "https://api.github.com/repos/deherve/SysSound/releases/latest";

/// Newer version found (e.g. "0.1.2"), if any.
pub static NEW: Mutex<Option<String>> = Mutex::new(None);
static FRESH: AtomicBool = AtomicBool::new(false);

/// true once, right after a newer version was found (to show a toast).
pub fn take_fresh() -> bool {
    FRESH.swap(false, Ordering::SeqCst)
}

fn parse(v: &str) -> Option<[u32; 3]> {
    let mut it = v.trim().trim_start_matches('v').split('.');
    let r = [it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?];
    it.next().is_none().then_some(r)
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    matches!((parse(remote), parse(local)), (Some(r), Some(l)) if r > l)
}

/// Value of `"tag_name": "..."` in the GitHub API answer.
fn tag_of(json: &str) -> Option<String> {
    let rest = &json[json.find("\"tag_name\"")? + 10..];
    let rest = &rest[rest.find('"')? + 1..];
    Some(rest[..rest.find('"')?].to_string())
}

fn fetch() -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("curl.exe")
        .args(["-s", "-m", "10", "-H", "User-Agent: SysSound-update-check", API_URL])
        .creation_flags(0x0800_0000)
        .output()
        .ok()?;
    tag_of(&String::from_utf8_lossy(&out.stdout))
}

/// 0 = never checked, 1 = checking, 2 = up to date, 3 = failed (no connection...), 4 = newer version found
static STATUS: AtomicU8 = AtomicU8::new(0);

pub fn status() -> u8 {
    STATUS.load(Ordering::SeqCst)
}

fn check_once() {
    STATUS.store(1, Ordering::SeqCst);
    let st = match fetch() {
        None => 3,
        Some(tag) if is_newer(&tag, CURRENT) => {
            let v = tag.trim_start_matches('v').to_string();
            if let Ok(mut n) = NEW.lock() {
                if n.as_deref() != Some(&v) {
                    *n = Some(v);
                    FRESH.store(true, Ordering::SeqCst);
                }
            }
            4
        }
        Some(_) => 2,
    };
    STATUS.store(st, Ordering::SeqCst);
}

/// "Check now" button (the result shows in `status()`).
pub fn check_now() {
    if status() != 1 {
        std::thread::spawn(check_once);
    }
}

/// First check 20 s after start (a failure, e.g. no network yet at logon, is retried every 2 min), then every hour.
pub fn spawn_checker() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(20));
        loop {
            check_once();
            std::thread::sleep(std::time::Duration::from_secs(if status() == 3 { 120 } else { 3600 }));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically_up_to_the_0_2_0_rollover() {
        assert!(is_newer("v0.1.2", "0.1.1"));
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(!is_newer("0.1.1", "0.1.1"));
        assert!(!is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("garbage", "0.1.1"));
    }

    // Manuel : interroge vraiment GitHub. `cargo test update_live -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn update_live() {
        let tag = fetch();
        println!("tag = {tag:?}, plus récent que 0.1.1 : {:?}", tag.as_deref().map(|t| is_newer(t, "0.1.1")));
    }

    #[test]
    fn tag_is_read_from_the_api_answer() {
        assert_eq!(tag_of("{\n  \"url\": \"x\",\n  \"tag_name\": \"v0.1.2\",\n  \"name\": \"y\"}").as_deref(), Some("v0.1.2"));
        assert_eq!(tag_of("{\"message\":\"Not Found\"}"), None);
    }
}
