//! Update check against the public GitHub repo releases API.
//! Public repo: Pankajpavan5/shizuku-mcp-server. No auth, no secrets logged.

use crate::app::UpdateCheck;
use crate::protocol::APP_VERSION;

const RELEASES_LATEST: &str =
    "https://api.github.com/repos/Pankajpavan5/shizuku-mcp-server/releases/latest";
const USER_AGENT: &str = "ShizukuRelay/1.0";

pub fn check_latest() -> UpdateCheck {
    match fetch_latest_tag() {
        Ok(tag) => {
            let clean = normalize_version(&tag);
            if version_newer(&clean, APP_VERSION) {
                UpdateCheck::Available(clean)
            } else {
                UpdateCheck::UpToDate(clean)
            }
        }
        Err(e) => UpdateCheck::Failed(e),
    }
}

fn fetch_latest_tag() -> Result<String, String> {
    let resp = ureq::get(RELEASES_LATEST)
        .set("User-Agent", USER_AGENT)
        .set("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(15))
        .call()
        .map_err(|e| e.to_string())?;

    let body: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
    let tag = body
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if tag.is_empty() {
        return Err("no tag_name in release".into());
    }
    Ok(tag)
}

/// "v1.2.3" -> "1.2.3".
pub fn normalize_version(tag: &str) -> String {
    tag.trim().trim_start_matches('v').trim().to_string()
}

/// Simple semver-ish compare: a > b. Non-numeric parts compared as 0.
pub fn version_newer(a: &str, b: &str) -> bool {
    let pa = parse_ver(a);
    let pb = parse_ver(b);
    pa > pb
}

fn parse_ver(v: &str) -> (u64, u64, u64) {
    let mut it = v.split(|c| c == '.' || c == '-' || c == '+').map(|p| {
        p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse::<u64>().unwrap_or(0)
    });
    let major = it.next().unwrap_or(0);
    let minor = it.next().unwrap_or(0);
    let patch = it.next().unwrap_or(0);
    (major, minor, patch)
}
