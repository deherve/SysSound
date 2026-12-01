//! Update check: asks GitHub for the latest release tag (through the curl.exe shipped with Windows 10+, no extra
//! dependency, nothing about the user is sent) and remembers a newer version. The user installs it from the release page.
use std::sync::atomic::{AtomicBool, Ordering};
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

/// Checks 20 s after start, then every 6 h.
pub fn spawn_checker() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(20));
        if let Some(tag) = fetch() {
            if is_newer(&tag, CURRENT) {
                let v = tag.trim_start_matches('v').to_string();
                if let Ok(mut n) = NEW.lock() {
                    if n.as_deref() != Some(&v) {
                        *n = Some(v);
                        FRESH.store(true, Ordering::SeqCst);
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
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

    #[test]
    fn tag_is_read_from_the_api_answer() {
        assert_eq!(tag_of("{\n  \"url\": \"x\",\n  \"tag_name\": \"v0.1.2\",\n  \"name\": \"y\"}").as_deref(), Some("v0.1.2"));
        assert_eq!(tag_of("{\"message\":\"Not Found\"}"), None);
    }
}
