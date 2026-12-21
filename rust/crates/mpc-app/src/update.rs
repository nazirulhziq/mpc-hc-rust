//! GitHub release update check.
//!
//! No HTTP client dependency: the check shells out to `curl`, which ships with
//! Windows 10 1803+ and every mainstream Linux distribution, and parses the
//! small JSON response for `tag_name`. Everything that can be pure (parsing,
//! version comparison) is covered by unit tests.

use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};

const API_URL: &str = "https://api.github.com/repos/nazirulhziq/mpc-hc-rust/releases/latest";
/// Version compiled into this build (`rust/Cargo.toml`).
pub(crate) const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// State of the update check shown in the About panel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// Tag of a newer release, e.g. `v0.6.1`.
    Available(String),
    /// Downloading the installer / launching it.
    Installing(String),
    Failed(String),
}

/// Pull `tag_name` out of a GitHub `releases/latest` JSON body.
pub(crate) fn parse_tag(json: &str) -> Option<String> {
    let key = "\"tag_name\"";
    let at = json.find(key)?;
    let rest = &json[at + key.len()..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    let tag = rest[..end].trim();
    (!tag.is_empty()).then(|| tag.to_string())
}

/// Split a version tag like `v1.2.3-rc1` into its numeric `(major, minor,
/// patch)` parts (missing parts are zero, non-numeric suffixes ignored).
fn parts(version: &str) -> (u64, u64, u64) {
    let v = version.trim().trim_start_matches(['v', 'V']);
    let mut it = v
        .split(['.', '-', '+'])
        .map(|p| p.parse::<u64>().unwrap_or(0));
    (
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    )
}

/// True when `latest` is a strictly newer release than `current`.
pub(crate) fn is_newer(current: &str, latest: &str) -> bool {
    parts(latest) > parts(current)
}

/// Hide the console window a helper process would otherwise flash on Windows
/// (the update check runs curl in the background; no shell should ever pop up
/// on screen).
fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Query the GitHub API for the newest release tag (blocking; call from a
/// worker thread).
pub(crate) fn fetch_latest_tag() -> Result<String, String> {
    let body = curl_text(API_URL)?;
    parse_tag(&body).ok_or_else(|| "no release tag in GitHub response".to_string())
}

/// A release: tag + `(name, download_url)` pairs for its assets.
pub(crate) struct Release {
    pub tag: String,
    pub assets: Vec<(String, String)>,
}

/// Pull every `browser_download_url` out of the JSON; the asset name is the
/// last path segment of the URL.
pub(crate) fn parse_assets(json: &str) -> Vec<(String, String)> {
    let key = "\"browser_download_url\"";
    let mut out = Vec::new();
    let mut rest = json;
    while let Some(at) = rest.find(key) {
        rest = &rest[at + key.len()..];
        let Some(colon) = rest.find(':') else { break };
        let after = rest[colon + 1..].trim_start();
        let Some(stripped) = after.strip_prefix('"') else {
            break;
        };
        let Some(end) = stripped.find('"') else { break };
        let url = &stripped[..end];
        if let Some(name) = url.rsplit('/').next().filter(|n| !n.is_empty()) {
            out.push((name.to_string(), url.to_string()));
        }
        rest = &stripped[end..];
    }
    out
}

/// Asset to install for this platform: the MSI on Windows, the .deb on Linux.
pub(crate) fn pick_asset(assets: &[(String, String)]) -> Option<(String, String)> {
    #[cfg(windows)]
    let wanted = [".msi"];
    #[cfg(not(windows))]
    let wanted = [".deb", ".tar.gz"];
    for suffix in wanted {
        if let Some(found) = assets
            .iter()
            .find(|(name, _)| name.ends_with(suffix))
            .cloned()
        {
            return Some(found);
        }
    }
    None
}

/// Fetch the newest release: tag + assets.
pub(crate) fn fetch_release() -> Result<Release, String> {
    let body = curl_text(API_URL)?;
    let tag = parse_tag(&body).ok_or_else(|| "no release tag in GitHub response".to_string())?;
    Ok(Release {
        tag,
        assets: parse_assets(&body),
    })
}

fn curl_text(url: &str) -> Result<String, String> {
    let mut cmd = Command::new("curl");
    hide_console(&mut cmd);
    let output = cmd
        .args([
            "-sS",
            "-f",
            "--max-time",
            "10",
            "-H",
            "User-Agent: mpc-hc-rust-update-check",
            "-H",
            "Accept: application/vnd.github+json",
            url,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("could not run curl: {e}"))?;
    if !output.status.success() {
        return Err(format!("GitHub returned {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Download `url` to `dest` (blocking, curl with progress hidden).
fn download(url: &str, dest: &std::path::Path) -> Result<(), String> {
    let mut cmd = Command::new("curl");
    hide_console(&mut cmd);
    let status = cmd
        .args(["-sS", "-f", "-L", "--max-time", "600", "-o"])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("could not run curl: {e}"))?;
    if !status.success() {
        return Err(format!("download failed ({status})"));
    }
    Ok(())
}

/// Launch the downloaded installer so it installs this app in place.
fn launch_installer(path: &std::path::Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        let mut cmd = Command::new("msiexec");
        hide_console(&mut cmd);
        cmd.args(["/i"]).arg(path).args(["/passive", "/norestart"]);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("could not start the installer: {e}"))
    }
    #[cfg(not(windows))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("could not open the package: {e}"))
    }
}

/// Seamless update: fetch the newest release, download the installer for this
/// platform into the temp dir and start it. Returns the downloaded file name.
pub(crate) fn download_and_install() -> Result<String, String> {
    let release = fetch_release()?;
    let (name, url) = pick_asset(&release.assets)
        .ok_or_else(|| format!("no installer asset in release {}", release.tag))?;
    let dest = std::env::temp_dir().join(&name);
    download(&url, &dest)?;
    launch_installer(&dest)?;
    Ok(name)
}

/// Run the check on a background thread; the receiver yields the result.
pub(crate) fn spawn_check() -> Receiver<Result<String, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(fetch_latest_tag());
    });
    rx
}

/// Human-readable status line for the About panel.
pub(crate) fn status_line(state: &State) -> String {
    match state {
        State::Idle => format!("Version {CURRENT} — press Check for updates"),
        State::Checking => "Checking GitHub for updates…".to_string(),
        State::UpToDate => format!("You are up to date (v{CURRENT})"),
        State::Installing(tag) => format!("Downloading and installing {tag}…"),
        State::Available(tag) => {
            if is_newer(CURRENT, tag) {
                format!("Update available: {tag} (you have v{CURRENT})")
            } else {
                format!("You are up to date (v{CURRENT})")
            }
        }
        State::Failed(why) => format!("Update check failed: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tag_name_from_github_json() {
        let body = r#"{"url":"https://api.github.com/repos/x/y/releases/1","tag_name":"v0.6.1","name":"v0.6.1","draft":false}"#;
        assert_eq!(parse_tag(body).as_deref(), Some("v0.6.1"));
        assert_eq!(
            parse_tag(r#"{"tag_name": "v1.0.0"}"#).as_deref(),
            Some("v1.0.0")
        );
        assert_eq!(parse_tag("{}"), None);
        assert_eq!(parse_tag(r#"{"tag_name":""}"#), None);
        assert_eq!(parse_tag("not json"), None);
    }

    #[test]
    fn parses_asset_download_urls() {
        let body = r#"{"tag_name":"v1.0.0","assets":[{"name":"mpc-app_1.0.0_x64_en-US.msi","browser_download_url":"https://github.com/x/y/releases/download/v1.0.0/mpc-app_1.0.0_x64_en-US.msi"},{"name":"mpc-app_1.0.0_amd64.deb","browser_download_url":"https://github.com/x/y/releases/download/v1.0.0/mpc-app_1.0.0_amd64.deb"}]}"#;
        let assets = parse_assets(body);
        assert_eq!(assets.len(), 2);
        assert!(assets[0].0.ends_with(".msi"));
        assert!(assets[1].0.ends_with(".deb"));
        if cfg!(windows) {
            assert!(pick_asset(&assets).unwrap().0.ends_with(".msi"));
        } else {
            assert!(pick_asset(&assets).unwrap().0.ends_with(".deb"));
        }
        assert!(pick_asset(&[]).is_none());
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("0.5.2", "v0.6.0"));
        assert!(is_newer("v0.5.2", "v0.5.10"));
        assert!(is_newer("0.5.2", "0.5.3"));
        assert!(is_newer("1.0.0", "2.0.0"));
        assert!(!is_newer("0.5.2", "0.5.2"));
        assert!(!is_newer("v0.5.2", "v0.5.2"));
        assert!(!is_newer("0.6.0", "v0.5.9"));
        // Pre-release suffixes compare by their numeric core only.
        assert!(!is_newer("0.6.0", "0.6.0-rc1"));
        assert!(is_newer("0.5.9", "0.6.0-rc1"));
    }

    #[test]
    fn status_line_reports_each_state() {
        assert!(status_line(&State::Checking).contains("Checking"));
        assert!(status_line(&State::UpToDate).contains("up to date"));
        assert!(status_line(&State::Available("v9.9.9".into())).contains("v9.9.9"));
        assert!(status_line(&State::Available("v0.0.1".into())).contains("up to date"));
        assert!(status_line(&State::Failed("offline".into())).contains("offline"));
    }
}
