//! Checking GitHub for a newer release, and fetching its installer.

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::Deserialize;

const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/MathieuVn/ACR-Mods-Manager/releases/latest";
const USER_AGENT: &str = concat!("ACR-Mods-Manager/", env!("CARGO_PKG_VERSION"));

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub page_url: String,
    /// Download URL of the `-setup.exe` asset, when the release has one.
    pub setup_url: Option<String>,
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    html_url: String,
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
}

/// The latest published (non-prerelease) release.
pub fn latest() -> Result<Release> {
    let release: ApiRelease = ureq::get(LATEST_RELEASE_URL)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .context("contacting GitHub")?
        .body_mut()
        .read_json()
        .context("reading the GitHub release")?;
    let setup_url =
        release.assets.iter().find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe")).map(|a| a.browser_download_url.clone());
    Ok(Release {
        version: release.tag_name.trim_start_matches('v').to_string(),
        page_url: release.html_url,
        setup_url,
    })
}

fn parse(version: &str) -> Option<Vec<u64>> {
    let core = version.trim_start_matches('v').split(['-', '+']).next()?;
    core.split('.').map(|p| p.parse().ok()).collect()
}

/// Whether `candidate` is a higher `major.minor.patch` than `current`. Unparsable versions are never newer.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse(candidate), parse(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Whether this copy was installed by the installer (its uninstaller sits next to the exe), as opposed to the
/// portable zip.
pub fn is_installed() -> bool {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("unins000.exe").is_file())).unwrap_or(false)
}

/// Downloads the installer into the temp folder. `progress(done, total)` reports bytes.
pub fn download_setup(release: &Release, progress: &dyn Fn(u64, u64)) -> Result<PathBuf> {
    let url = release.setup_url.as_deref().context("this release has no installer")?;
    let mut response = ureq::get(url).header("User-Agent", USER_AGENT).call().context("downloading the installer")?;
    let total = response.body().content_length().unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ACR-Mods-Manager-{}-setup.exe", release.version));
    let mut out = File::create(&path).with_context(|| format!("creating {}", path.display()))?;
    let mut reader = response.body_mut().as_reader();
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).context("downloading the installer")?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    out.sync_all()?;
    anyhow::ensure!(total == 0 || done == total, "download incomplete ({done} of {total} bytes)");
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("1.0.10", "1.0.9"));
        assert!(is_newer("v2.0.0", "1.9.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.0", "1.0.0"));
        assert!(!is_newer("1.0.0-beta", "1.0.0"));
        assert!(!is_newer("garbage", "1.0.0"));
    }
}
