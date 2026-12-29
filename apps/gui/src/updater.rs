//! In-app updates from the public GitHub Releases repository
//! `john102594/CabinetCraft-releases` (the source repository stays private and publishes its
//! release assets here, so normal updates need no GitHub token).
//!
//! The check reads the releases list (newest first, prereleases included, drafts skipped) and picks
//! the highest semantic version above the running one. `CABINETCRAFT_GITHUB_TOKEN` is supported
//! only as an optional override for private forks or testing (fine-grained tokens need
//! `Contents: Read`); without it, public assets download from `browser_download_url`. With a token,
//! the request uses the GitHub release asset API endpoint instead.
//!
//! Assets are picked by platform:
//! - Linux x86_64: `cabinetcraft-linux-x86_64.tar.gz`
//! - Windows x86_64: `cabinetcraft-windows-x86_64.zip` for portable writable folders outside
//!   Program Files, otherwise `cabinetcraft-windows-x86_64.msi`
//! - macOS aarch64/x86_64: `cabinetcraft-macos-arm64.tar.gz` / `cabinetcraft-macos-x86_64.tar.gz`
//!
//! Downloads stream over HTTPS (ureq + rustls) into a temporary file, capped at 600 MB and checked
//! against the asset size when GitHub reports it. The optional `digest` field is parsed and shown
//! as a tooltip, but not verified here: authenticity relies on HTTPS/TLS and GitHub's transport,
//! and the archives are not code-signed by CabinetCraft.
//!
//! Installation replaces the binaries next to the running executable:
//! - Unix (Linux/macOS): new `cabinetcraft` and optional `cabinetcraft-render` are written to
//!   temp files in the executable folder, made executable and atomically renamed into place. A
//!   macOS install must live in a writable `CabinetCraft.app/Contents/MacOS` folder; DMG and
//!   Homebrew installs are told to update from the release page. A detached `sh` helper waits for
//!   the current PID to exit and then starts the new program.
//! - Windows portable (writable folder outside Program Files): the running `cabinetcraft.exe` is
//!   renamed to `cabinetcraft.exe.old-<pid>` (same for the render helper and console wrapper), the
//!   new files take its place, and a hidden PowerShell helper waits for the PID, deletes the old
//!   files and starts the new executable. Leftover old files are cleaned up on the next start.
//! - Windows MSI installs: the MSI downloads to the system temp folder and runs elevated through
//!   `Start-Process msiexec.exe ... -Verb RunAs -Wait -PassThru` (UAC prompt). Exit code 0 or 3010
//!   (reboot pending) counts as success; the helper then restarts the installed executable.
//!
//! If any open document has unsaved changes, installation still replaces the binaries but
//! does not schedule the automatic restart; the window tells the user to save and restart manually.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Color32, RichText};
use semver::Version;
use serde::Deserialize;

use crate::i18n::t;

const RELEASES_URL: &str =
    "https://api.github.com/repos/john102594/CabinetCraft-releases/releases?per_page=30";
const RELEASES_PAGE: &str = "https://github.com/john102594/CabinetCraft-releases/releases";
const API_ASSETS_URL: &str =
    "https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/";
const DOWNLOAD_ACCEPT: &str = "application/octet-stream";
const TOKEN_ENV: &str = "CABINETCRAFT_GITHUB_TOKEN";
const MAX_DOWNLOAD_SIZE: u64 = 600 * 1024 * 1024;
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

/// One downloadable file of a release.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Asset {
    #[serde(default)]
    pub id: Option<u64>,
    #[serde(default)]
    pub name: String,
    /// GitHub API asset URL (`https://api.github.com/repos/.../releases/assets/{id}`).
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub browser_download_url: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Deserialize)]
struct RawRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// A published release newer than the running version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    /// Normalized semantic version without the leading `v`.
    pub version: String,
    /// Original tag, for example `v0.29.0`.
    pub tag_name: String,
    pub name: String,
    pub body: String,
    pub html_url: String,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}

/// Result of asking GitHub for a newer release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Available(ReleaseInfo),
    Error(String),
}

/// Result of a successful installation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installed {
    /// A detached helper will start the new executable once this process exits.
    pub restart_scheduled: bool,
}

/// Progress reported while installing an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    Download { downloaded: u64, total: Option<u64> },
    Installing,
}

/// Archive binary names for the current platform. Pure so tests can cover every platform.
pub fn asset_name(os: &str, arch: &str, windows_portable: bool) -> Result<&'static str, String> {
    match (os, arch) {
        ("linux", "x86_64") => Ok("cabinetcraft-linux-x86_64.tar.gz"),
        ("windows", "x86_64") => Ok(if windows_portable {
            "cabinetcraft-windows-x86_64.zip"
        } else {
            "cabinetcraft-windows-x86_64.msi"
        }),
        ("macos", "aarch64") => Ok("cabinetcraft-macos-arm64.tar.gz"),
        ("macos", "x86_64") => Ok("cabinetcraft-macos-x86_64.tar.gz"),
        _ => Err(t(format!(
            "Automatic updates are not supported on this platform ({} {}).",
            os, arch
        ))),
    }
}

fn os_name() -> &'static str {
    std::env::consts::OS
}

fn arch_name() -> &'static str {
    std::env::consts::ARCH
}

fn github_token() -> Option<String> {
    std::env::var(TOKEN_ENV)
        .ok()
        .map(|token| token.trim().to_string())
        .filter(|token| !token.is_empty())
}

fn user_agent() -> String {
    format!("cabinetcraft/{}", env!("CARGO_PKG_VERSION"))
}

fn parse_tag(tag: &str) -> Option<Version> {
    let trimmed = tag.trim();
    let stripped = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Version::parse(stripped).ok()
}

fn select_asset<'a>(
    release: &'a ReleaseInfo,
    os: &str,
    arch: &str,
    windows_portable: bool,
) -> Result<&'a Asset, String> {
    let expected = asset_name(os, arch, windows_portable)?;
    release
        .assets
        .iter()
        .find(|asset| asset.name == expected)
        .ok_or_else(|| {
            let url = if release.html_url.trim().is_empty() {
                RELEASES_PAGE
            } else {
                release.html_url.as_str()
            };
            t(format!(
                "Release {} has no compatible download for this platform ({} {}). Download it from: {}",
                release.tag_name, os, arch, url
            ))
        })
}

fn select_asset_for_current(release: &ReleaseInfo) -> Result<&Asset, String> {
    select_asset(release, os_name(), arch_name(), current_windows_portable())
}

fn evaluate_releases(
    json: &str,
    current: &Version,
    os: &str,
    arch: &str,
    windows_portable: bool,
) -> CheckResult {
    let raw: Vec<RawRelease> = match serde_json::from_str(json) {
        Ok(raw) => raw,
        Err(error) => {
            return CheckResult::Error(t(format!("Could not read the release list: {}", error)));
        }
    };
    let mut best: Option<(Version, ReleaseInfo)> = None;
    for release in raw {
        if release.draft {
            continue;
        }
        let Some(version) = parse_tag(&release.tag_name) else {
            continue;
        };
        if &version <= current {
            continue;
        }
        if best
            .as_ref()
            .is_some_and(|(best_version, _)| &version <= best_version)
        {
            continue;
        }
        let tag_name = release.tag_name.trim().to_string();
        let name = if release.name.trim().is_empty() {
            tag_name.clone()
        } else {
            release.name
        };
        let info = ReleaseInfo {
            version: version.to_string(),
            tag_name,
            name,
            body: release.body,
            html_url: release.html_url,
            prerelease: release.prerelease,
            assets: release.assets,
        };
        best = Some((version, info));
    }
    let Some((_, release)) = best else {
        return CheckResult::UpToDate;
    };
    if let Err(error) = select_asset(&release, os, arch, windows_portable) {
        return CheckResult::Error(error);
    }
    CheckResult::Available(release)
}

fn check_releases_at(
    api_url: &str,
    token: Option<&str>,
    current: &Version,
    os: &str,
    arch: &str,
    windows_portable: bool,
) -> CheckResult {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(CHECK_TIMEOUT))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let mut request = agent
        .get(api_url)
        .header("User-Agent", user_agent())
        .header("Accept", "application/vnd.github+json");
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let mut response = match request.call() {
        Ok(response) => response,
        Err(error) => {
            return CheckResult::Error(t(format!(
                "Could not reach GitHub to check for updates: {}",
                error
            )));
        }
    };
    let status = response.status().as_u16();
    let rate_remaining = response
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let body = response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_string();
    if !(200..300).contains(&status) {
        let body_text = body.as_ref().map(|text| text.as_str()).unwrap_or_default();
        if status == 404 {
            return CheckResult::Error(t(
                "Release information was not found (HTTP 404). Check your connection or whether the release repository has published releases.",
            ));
        }
        if status == 403 || status == 429 {
            let limited = status == 429
                || rate_remaining.as_deref() == Some("0")
                || body_text.to_ascii_lowercase().contains("rate limit");
            if limited {
                return CheckResult::Error(t(format!(
                    "GitHub rate limit reached (HTTP {}). Try again later.",
                    status
                )));
            }
            return CheckResult::Error(t(format!(
                "GitHub refused the request (HTTP {}). Check your connection and try again.",
                status
            )));
        }
        return CheckResult::Error(t(format!(
            "GitHub returned HTTP {} while checking for updates.",
            status
        )));
    }
    let text = match body {
        Ok(text) => text,
        Err(error) => {
            return CheckResult::Error(t(format!("Could not read the release list: {}", error)));
        }
    };
    evaluate_releases(&text, current, os, arch, windows_portable)
}

fn check_for_update() -> CheckResult {
    let current = match Version::parse(env!("CARGO_PKG_VERSION")) {
        Ok(version) => version,
        Err(error) => {
            return CheckResult::Error(t(format!("Could not read the current version: {}", error)));
        }
    };
    check_releases_at(
        RELEASES_URL,
        github_token().as_deref(),
        &current,
        os_name(),
        arch_name(),
        current_windows_portable(),
    )
}

fn unique_suffix() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let counter = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{}-{}-{}", std::process::id(), nanos, counter)
}

fn dir_writable(dir: &Path) -> bool {
    let path = dir.join(format!(".cabinetcraft-write-test-{}", unique_suffix()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&path);
            true
        }
        Err(_) => false,
    }
}

fn under_program_files_in(path: &Path, roots: &[String]) -> bool {
    let text = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    for root in roots {
        let root = root.trim();
        if root.is_empty() {
            continue;
        }
        let root = root.replace('\\', "/").to_ascii_lowercase();
        let root = root.trim_end_matches('/');
        if !root.is_empty() && (text == root || text.starts_with(&format!("{root}/"))) {
            return true;
        }
    }
    let padded = format!("{}/", text.trim_end_matches('/'));
    padded.contains("/program files/") || padded.contains("/program files (x86)/")
}

fn is_under_program_files(path: &Path) -> bool {
    let roots: Vec<String> = [
        std::env::var("ProgramFiles").ok(),
        std::env::var("ProgramFiles(x86)").ok(),
        std::env::var("ProgramW6432").ok(),
    ]
    .into_iter()
    .flatten()
    .collect();
    under_program_files_in(path, &roots)
}

fn windows_portable_install(dir: &Path) -> bool {
    !is_under_program_files(dir) && dir_writable(dir)
}

fn current_windows_portable() -> bool {
    if os_name() != "windows" {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    windows_portable_install(dir)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DownloadRequest {
    url: String,
    accept: &'static str,
    authenticated: bool,
}

fn is_https_url(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("https://")
}

fn asset_api_url(id: u64) -> String {
    format!("{API_ASSETS_URL}{id}")
}

/// Picks where and how to fetch an asset: with the optional token override, the API asset URL
/// and auth; without a token (or without an API URL), the public `browser_download_url`.
fn choose_download_request(asset: &Asset, token: Option<&str>) -> DownloadRequest {
    let has_token = token.is_some_and(|token| !token.trim().is_empty());
    if has_token {
        let api_url = asset
            .url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(str::to_string)
            .or_else(|| asset.id.map(asset_api_url));
        if let Some(url) = api_url {
            return DownloadRequest {
                url,
                accept: DOWNLOAD_ACCEPT,
                authenticated: true,
            };
        }
    }
    DownloadRequest {
        url: asset.browser_download_url.trim().to_string(),
        accept: DOWNLOAD_ACCEPT,
        authenticated: false,
    }
}

fn release_page_url(known: Option<&str>) -> &str {
    known
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .unwrap_or(RELEASES_PAGE)
}

fn download_asset_to(
    asset: &Asset,
    path: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let token = github_token();
    let request = choose_download_request(asset, token.as_deref());
    if !is_https_url(&request.url) {
        return Err(t("The update download address must use HTTPS."));
    }
    if let Some(total) = asset.size
        && total > MAX_DOWNLOAD_SIZE
    {
        return Err(t("The update is larger than 600 MB."));
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .http_status_as_error(false)
        .https_only(true)
        .build()
        .new_agent();
    let mut call = agent
        .get(&request.url)
        .header("User-Agent", user_agent())
        .header("Accept", request.accept);
    if request.authenticated
        && let Some(token) = token.as_deref()
    {
        call = call.header("Authorization", format!("Bearer {token}"));
    }
    let mut response = match call.call() {
        Ok(response) => response,
        Err(error) => {
            return Err(t(format!("Could not download the update: {}", error)));
        }
    };
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(t(format!("Could not download the update: HTTP {}", status)));
    }
    let file = fs::File::create(path)
        .map_err(|error| t(format!("Could not write the update files: {}", error)))?;
    let mut writer = BufWriter::new(file);
    let mut reader = response.body_mut().as_reader().take(MAX_DOWNLOAD_SIZE + 1);
    let mut buffer = vec![0u8; 64 * 1024];
    let mut downloaded: u64 = 0;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| t(format!("Could not download the update: {}", error)))?;
        if read == 0 {
            break;
        }
        downloaded += read as u64;
        if downloaded > MAX_DOWNLOAD_SIZE {
            return Err(t("The update is larger than 600 MB."));
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|error| t(format!("Could not write the update files: {}", error)))?;
        progress(downloaded, asset.size);
    }
    writer
        .flush()
        .map_err(|error| t(format!("Could not write the update files: {}", error)))?;
    drop(writer);
    if let Some(expected) = asset.size
        && downloaded != expected
    {
        return Err(t(format!(
            "The downloaded file size does not match the expected size ({} of {} bytes).",
            downloaded, expected
        )));
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Binaries {
    main: Vec<u8>,
    render: Option<Vec<u8>>,
    console: Option<Vec<u8>>,
}

fn read_block(reader: &mut impl Read) -> Result<Option<[u8; 512]>, String> {
    let mut block = [0u8; 512];
    let mut filled = 0usize;
    while filled < 512 {
        let read = reader
            .read(&mut block[filled..])
            .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
        if read == 0 {
            if filled == 0 {
                return Ok(None);
            }
            return Err(t("The update archive is damaged."));
        }
        filled += read;
    }
    if block.iter().all(|&byte| byte == 0) {
        return Ok(None);
    }
    Ok(Some(block))
}

fn header_field(block: &[u8; 512], start: usize, len: usize) -> &[u8] {
    let field = &block[start..start + len];
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    &field[..end]
}

fn parse_header_path(block: &[u8; 512]) -> Result<String, String> {
    let damaged = || t("The update archive is damaged.");
    let name = std::str::from_utf8(header_field(block, 0, 100))
        .map_err(|_| damaged())?
        .trim_end_matches(' ');
    let has_ustar = &block[257..262] == b"ustar";
    let prefix = if has_ustar {
        std::str::from_utf8(header_field(block, 345, 155))
            .map_err(|_| damaged())?
            .trim_end_matches(' ')
    } else {
        ""
    };
    let path = if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    };
    if path.is_empty() {
        return Err(damaged());
    }
    Ok(path)
}

fn parse_header_size(block: &[u8; 512]) -> Result<u64, String> {
    let damaged = || t("The update archive is damaged.");
    let field = &block[124..136];
    if field[0] & 0x80 != 0 {
        return Err(damaged());
    }
    let end = field
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(field.len());
    let text = std::str::from_utf8(&field[..end]).map_err(|_| damaged())?;
    let trimmed = text.trim_matches(|c| c == ' ' || c == '\0');
    if trimmed.is_empty() {
        return Ok(0);
    }
    let mut value: u64 = 0;
    for byte in trimmed.bytes() {
        if !(b'0'..=b'7').contains(&byte) {
            return Err(damaged());
        }
        value = value
            .checked_mul(8)
            .and_then(|v| v.checked_add(u64::from(byte - b'0')))
            .ok_or_else(damaged)?;
    }
    Ok(value)
}

fn validate_archive_path(path: &str) -> Result<(), String> {
    let trimmed = path.trim_end_matches('/');
    let suspicious = path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
        || path.chars().any(|c| c.is_control())
        || trimmed.is_empty()
        || trimmed
            .split('/')
            .any(|part| part.is_empty() || part == "..")
        || trimmed
            .split('/')
            .next()
            .is_some_and(|first| first.contains(':'));
    if suspicious {
        return Err(t(format!(
            "The update archive has an unsafe path: {}",
            path
        )));
    }
    Ok(())
}

fn basename(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

fn skip_bytes(reader: &mut impl Read, mut remaining: u64) -> Result<(), String> {
    let mut buffer = [0u8; 8192];
    while remaining > 0 {
        let want = remaining.min(buffer.len() as u64) as usize;
        let read = reader
            .read(&mut buffer[..want])
            .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
        if read == 0 {
            return Err(t("The update archive is damaged."));
        }
        remaining -= read as u64;
    }
    Ok(())
}

fn extract_tar_gz(reader: impl Read) -> Result<Binaries, String> {
    let mut decoder = flate2::read::GzDecoder::new(reader);
    let mut main: Option<Vec<u8>> = None;
    let mut render: Option<Vec<u8>> = None;
    let mut main_from_app = false;
    let mut render_from_app = false;
    while let Some(block) = read_block(&mut decoder)? {
        let path = parse_header_path(&block)?;
        let size = parse_header_size(&block)?;
        let typeflag = block[156];
        let regular = typeflag == 0 || typeflag == b'0';
        validate_archive_path(&path)?;
        let padded = (512 - (size % 512)) % 512;
        let base = basename(&path);
        let from_app = path.contains("/Contents/MacOS/");
        let wanted = if regular
            && base == "cabinetcraft"
            && (main.is_none() || (from_app && !main_from_app))
        {
            Some(0)
        } else if regular
            && base == "cabinetcraft-render"
            && (render.is_none() || (from_app && !render_from_app))
        {
            Some(1)
        } else {
            None
        };
        if let Some(slot) = wanted {
            if size > MAX_DOWNLOAD_SIZE {
                return Err(t("The update archive is too large."));
            }
            let length = usize::try_from(size).map_err(|_| t("The update archive is damaged."))?;
            let mut data = vec![0u8; length];
            decoder
                .read_exact(&mut data)
                .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
            skip_bytes(&mut decoder, padded)?;
            if slot == 0 {
                main = Some(data);
                main_from_app = from_app;
            } else {
                render = Some(data);
                render_from_app = from_app;
            }
        } else {
            skip_bytes(&mut decoder, size)?;
            skip_bytes(&mut decoder, padded)?;
        }
    }
    let main =
        main.ok_or_else(|| t("The update archive does not contain the CabinetCraft program."))?;
    Ok(Binaries {
        main,
        render,
        console: None,
    })
}

fn extract_zip(bytes: &[u8]) -> Result<Binaries, String> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(bytes))
        .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
    let mut main: Option<Vec<u8>> = None;
    let mut render: Option<Vec<u8>> = None;
    let mut console: Option<Vec<u8>> = None;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
        let raw_name = entry
            .name()
            .map_err(|error| t(format!("Could not read the update archive: {}", error)))?
            .to_string();
        validate_archive_path(&raw_name)?;
        if entry.is_dir() {
            continue;
        }
        let is_symlink = entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000);
        if is_symlink {
            continue;
        }
        let base = basename(&raw_name);
        let slot = match base {
            "cabinetcraft.exe" if main.is_none() => Some(0),
            "cabinetcraft-render.exe" if render.is_none() => Some(1),
            "cabinetcraft.com" if console.is_none() => Some(2),
            _ => None,
        };
        let Some(slot) = slot else {
            continue;
        };
        let size = entry.size();
        if size > MAX_DOWNLOAD_SIZE || usize::try_from(size).is_err() {
            return Err(t("The update archive is too large."));
        }
        let capacity = usize::try_from(size).unwrap_or(0).min(16 * 1024 * 1024);
        let mut data = Vec::with_capacity(capacity);
        (&mut entry)
            .take(MAX_DOWNLOAD_SIZE + 1)
            .read_to_end(&mut data)
            .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
        if data.len() as u64 > MAX_DOWNLOAD_SIZE {
            return Err(t("The update archive is too large."));
        }
        match slot {
            0 => main = Some(data),
            1 => render = Some(data),
            _ => console = Some(data),
        }
    }
    let main = main.ok_or_else(|| t("The update archive does not contain cabinetcraft.exe."))?;
    Ok(Binaries {
        main,
        render,
        console,
    })
}

fn is_macos_bundle_exe(exe: &Path) -> bool {
    let Some(macos) = exe.parent() else {
        return false;
    };
    if macos.file_name() != Some(OsStr::new("MacOS")) {
        return false;
    }
    let Some(contents) = macos.parent() else {
        return false;
    };
    if contents.file_name() != Some(OsStr::new("Contents")) {
        return false;
    }
    let Some(app) = contents.parent() else {
        return false;
    };
    app.file_name() == Some(OsStr::new("CabinetCraft.app"))
}

/// True for paths owned by Homebrew/Linuxbrew: Cellar/Caskroom under a brew prefix. Exact
/// path components avoid false matches like `myhomebrewstuff` or a file merely named `Cellar`.
fn is_homebrew_managed_path(path: &Path) -> bool {
    let normalized = path
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    let components: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if components
        .iter()
        .any(|part| matches!(*part, ".linuxbrew" | "linuxbrew" | "homebrew"))
    {
        return true;
    }
    components.iter().enumerate().any(|(index, part)| {
        matches!(*part, "cellar" | "caskroom")
            && index >= 2
            && components[index - 2] == "usr"
            && components[index - 1] == "local"
    })
}

fn unix_install_dir_for(exe: &Path, os: &str) -> Result<PathBuf, String> {
    let resolved = fs::canonicalize(exe).ok();
    if is_homebrew_managed_path(exe) || resolved.as_deref().is_some_and(is_homebrew_managed_path) {
        return Err(t(
            "This copy is managed by Homebrew; run brew upgrade to update it.",
        ));
    }
    let Some(dir) = exe.parent() else {
        return Err(t("Could not replace the program."));
    };
    if os == "macos" {
        if !is_macos_bundle_exe(exe) || !dir_writable(dir) {
            return Err(t(
                "Automatic updates need a writable CabinetCraft.app/Contents/MacOS folder. For DMG or Homebrew installs, download the update from the release page.",
            ));
        }
        return Ok(dir.to_path_buf());
    }
    if !dir_writable(dir) {
        return Err(t(format!(
            "The installation folder is not writable ({}). Download the update manually from the release page.",
            dir.display()
        )));
    }
    Ok(dir.to_path_buf())
}

#[cfg(unix)]
fn set_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn replace_unix_binaries(dir: &Path, binaries: &Binaries) -> Result<(), String> {
    let suffix = unique_suffix();
    let main_tmp = dir.join(format!(".cabinetcraft.new-{suffix}"));
    let render_tmp = dir.join(format!(".cabinetcraft-render.new-{suffix}"));
    let write_temp = |path: &Path, bytes: &[u8]| -> Result<(), String> {
        fs::write(path, bytes)
            .map_err(|error| t(format!("Could not write the update files: {}", error)))?;
        set_executable(path)
            .map_err(|error| t(format!("Could not write the update files: {}", error)))
    };
    if let Err(error) = write_temp(&main_tmp, &binaries.main) {
        let _ = fs::remove_file(&main_tmp);
        return Err(error);
    }
    if let Some(render) = &binaries.render
        && let Err(error) = write_temp(&render_tmp, render)
    {
        let _ = fs::remove_file(&main_tmp);
        let _ = fs::remove_file(&render_tmp);
        return Err(error);
    }
    if binaries.render.is_some()
        && let Err(error) = fs::rename(&render_tmp, dir.join("cabinetcraft-render"))
    {
        let _ = fs::remove_file(&main_tmp);
        let _ = fs::remove_file(&render_tmp);
        return Err(t(format!("Could not replace the program: {}", error)));
    }
    if let Err(error) = fs::rename(&main_tmp, dir.join("cabinetcraft")) {
        let _ = fs::remove_file(&main_tmp);
        return Err(t(format!("Could not replace the program: {}", error)));
    }
    Ok(())
}

fn restore_old_files(olds: &[(PathBuf, PathBuf)]) {
    for (old, final_path) in olds.iter().rev() {
        if old.exists() {
            if final_path.exists() {
                let _ = fs::remove_file(final_path);
            }
            let _ = fs::rename(old, final_path);
        }
    }
}

fn replace_windows_binaries(
    dir: &Path,
    binaries: &Binaries,
    pid: u32,
) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<(&str, &[u8])> = vec![("cabinetcraft.exe", &binaries.main)];
    if let Some(render) = &binaries.render {
        files.push(("cabinetcraft-render.exe", render));
    }
    if let Some(console) = &binaries.console {
        files.push(("cabinetcraft.com", console));
    }
    let mut olds: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (name, _) in &files {
        let final_path = dir.join(name);
        if final_path.exists() {
            let old_path = dir.join(format!("{name}.old-{pid}"));
            let _ = fs::remove_file(&old_path);
            if let Err(error) = fs::rename(&final_path, &old_path) {
                restore_old_files(&olds);
                return Err(t(format!("Could not replace the program: {}", error)));
            }
            olds.push((old_path, final_path));
        }
    }
    let mut temps: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (name, bytes) in &files {
        let temp = dir.join(format!("{name}.new-{pid}"));
        if let Err(error) = fs::write(&temp, bytes) {
            for (temp_path, _) in &temps {
                let _ = fs::remove_file(temp_path);
            }
            let _ = fs::remove_file(&temp);
            restore_old_files(&olds);
            return Err(t(format!("Could not write the update files: {}", error)));
        }
        temps.push((temp, dir.join(name)));
    }
    for (temp, final_path) in &temps {
        if let Err(error) = fs::rename(temp, final_path) {
            for (temp_path, _) in &temps {
                let _ = fs::remove_file(temp_path);
            }
            for (temp_path, final_path) in &temps {
                if !temp_path.exists() && final_path.exists() {
                    let _ = fs::remove_file(final_path);
                }
            }
            restore_old_files(&olds);
            return Err(t(format!("Could not replace the program: {}", error)));
        }
    }
    Ok(olds.into_iter().map(|(old, _)| old).collect())
}

fn cleanup_old_in(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let prefixes = [
        "cabinetcraft.exe.old-",
        "cabinetcraft-render.exe.old-",
        "cabinetcraft.com.old-",
    ];
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if prefixes.iter().any(|prefix| name.starts_with(prefix))
            && entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Removes leftover `*.old-<pid>` binaries from an earlier portable Windows update.
pub(crate) fn cleanup_old_files() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Some(dir) = exe.parent() {
        cleanup_old_in(dir);
    }
}

enum Target {
    UnixDir(PathBuf),
    WindowsPortableDir(PathBuf),
    WindowsMsi,
}

impl Target {
    fn temp_dir(&self) -> PathBuf {
        match self {
            Target::UnixDir(dir) | Target::WindowsPortableDir(dir) => dir.clone(),
            Target::WindowsMsi => std::env::temp_dir(),
        }
    }
}

fn plan_install(asset: &Asset) -> Result<Target, String> {
    match asset.name.as_str() {
        "cabinetcraft-linux-x86_64.tar.gz"
        | "cabinetcraft-macos-arm64.tar.gz"
        | "cabinetcraft-macos-x86_64.tar.gz" => {
            let exe = std::env::current_exe()
                .map_err(|error| t(format!("Could not find the installed program: {}", error)))?;
            let os = if asset.name.contains("macos") {
                "macos"
            } else {
                "linux"
            };
            Ok(Target::UnixDir(unix_install_dir_for(&exe, os)?))
        }
        "cabinetcraft-windows-x86_64.zip" => {
            let exe = std::env::current_exe()
                .map_err(|error| t(format!("Could not find the installed program: {}", error)))?;
            let Some(dir) = exe.parent() else {
                return Err(t("Could not replace the program."));
            };
            if is_under_program_files(dir) || !dir_writable(dir) {
                return Err(t(
                    "The portable installation folder is under Program Files or is not writable; use the MSI installer from the release page.",
                ));
            }
            Ok(Target::WindowsPortableDir(dir.to_path_buf()))
        }
        "cabinetcraft-windows-x86_64.msi" => Ok(Target::WindowsMsi),
        _ => Err(t(format!(
            "Automatic updates are not supported on this platform ({} {}).",
            os_name(),
            arch_name()
        ))),
    }
}

fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn relaunch_script_unix(pid: u32, exe: &Path) -> String {
    format!(
        "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done\nsleep 0.2\nexec {}",
        sh_quote(&exe.to_string_lossy())
    )
}

fn spawn_relaunch_unix(exe: &Path) -> Result<(), String> {
    let script = relaunch_script_unix(std::process::id(), exe);
    Command::new("sh")
        .arg("-c")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|error| t(format!("Could not schedule the restart: {}", error)))
}

fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

fn msi_install_script(msi: &Path) -> String {
    let path = ps_quote(&format!("\"{}\"", msi.to_string_lossy()));
    format!(
        "$ErrorActionPreference = 'Stop'; try {{ $p = Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i',{path},'/passive','/norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode }} catch {{ Write-Error $_; exit 1 }}"
    )
}

fn run_msi_installer(msi: &Path) -> Result<(), String> {
    let script = msi_install_script(msi);
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .output()
        .map_err(|error| t(format!("The installer could not be started: {}", error)))?;
    match output.status.code() {
        Some(0) | Some(3010) => Ok(()),
        Some(code) => Err(t(format!(
            "The installer failed or was cancelled (exit code {}).",
            code
        ))),
        None => Err(t("The installer failed or was cancelled.")),
    }
}

fn relaunch_script_windows(pid: u32, exe: &Path, old_files: &[PathBuf]) -> String {
    let mut lines = vec![
        "$ErrorActionPreference = 'SilentlyContinue'".to_string(),
        format!("Wait-Process -Id {pid} -ErrorAction SilentlyContinue"),
        "Start-Sleep -Milliseconds 300".to_string(),
    ];
    if !old_files.is_empty() {
        let items = old_files
            .iter()
            .map(|path| ps_quote(&path.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(",");
        lines.push(format!(
            "Remove-Item -LiteralPath {items} -Force -ErrorAction SilentlyContinue"
        ));
    }
    lines.push(format!(
        "Start-Process -FilePath {}",
        ps_quote(&exe.to_string_lossy())
    ));
    lines.join("; ")
}

fn spawn_relaunch_windows(exe: &Path, pid: u32, old_files: &[PathBuf]) -> Result<(), String> {
    let script = relaunch_script_windows(pid, exe, old_files);
    let mut command = Command::new("powershell");
    command
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| t(format!("Could not schedule the restart: {}", error)))
}

fn finish_relaunch(spawn: Result<(), String>) -> Installed {
    match spawn {
        Ok(()) => Installed {
            restart_scheduled: true,
        },
        Err(error) => {
            eprintln!("[updater] {error}");
            Installed {
                restart_scheduled: false,
            }
        }
    }
}

fn install_tar_gz(
    archive: &Path,
    dir: &Path,
    allow_restart: &AtomicBool,
) -> Result<Installed, String> {
    let file = fs::File::open(archive)
        .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
    let binaries = extract_tar_gz(file)?;
    replace_unix_binaries(dir, &binaries)?;
    if allow_restart.load(Ordering::Relaxed) {
        Ok(finish_relaunch(spawn_relaunch_unix(
            &dir.join("cabinetcraft"),
        )))
    } else {
        Ok(Installed {
            restart_scheduled: false,
        })
    }
}

fn install_zip(
    archive: &Path,
    dir: &Path,
    allow_restart: &AtomicBool,
) -> Result<Installed, String> {
    let bytes = fs::read(archive)
        .map_err(|error| t(format!("Could not read the update archive: {}", error)))?;
    let binaries = extract_zip(&bytes)?;
    let old_files = replace_windows_binaries(dir, &binaries, std::process::id())?;
    if allow_restart.load(Ordering::Relaxed) {
        Ok(finish_relaunch(spawn_relaunch_windows(
            &dir.join("cabinetcraft.exe"),
            std::process::id(),
            &old_files,
        )))
    } else {
        Ok(Installed {
            restart_scheduled: false,
        })
    }
}

fn install_msi(archive: &Path, allow_restart: &AtomicBool) -> Result<Installed, String> {
    run_msi_installer(archive)?;
    if !allow_restart.load(Ordering::Relaxed) {
        return Ok(Installed {
            restart_scheduled: false,
        });
    }
    let exe = std::env::current_exe()
        .map_err(|error| t(format!("Could not find the installed program: {}", error)))?;
    Ok(finish_relaunch(spawn_relaunch_windows(
        &exe,
        std::process::id(),
        &[],
    )))
}

fn download_and_install(
    asset: &Asset,
    allow_restart: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<Installed, String> {
    let target = plan_install(asset)?;
    let safe_name = asset
        .name
        .rsplit('/')
        .next()
        .filter(|name| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        })
        .unwrap_or("cabinetcraft-update.bin");
    let temp_archive = target.temp_dir().join(format!(
        ".cabinetcraft-update-{}-{safe_name}",
        unique_suffix()
    ));
    let download = download_asset_to(asset, &temp_archive, &mut |downloaded, total| {
        progress(Progress::Download { downloaded, total });
    });
    if let Err(error) = download {
        let _ = fs::remove_file(&temp_archive);
        return Err(error);
    }
    progress(Progress::Installing);
    let result = match &target {
        Target::UnixDir(dir) => install_tar_gz(&temp_archive, dir, allow_restart),
        Target::WindowsPortableDir(dir) => install_zip(&temp_archive, dir, allow_restart),
        Target::WindowsMsi => install_msi(&temp_archive, allow_restart),
    };
    let _ = fs::remove_file(&temp_archive);
    result
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CheckState {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InstallState {
    Idle,
    Downloading { downloaded: u64, total: Option<u64> },
    Installing,
    Installed { restart_scheduled: bool },
    Failed(String),
}

enum WorkerEvent {
    Progress(Progress),
    Done(Result<Installed, String>),
}

#[derive(Clone, Copy)]
enum WindowAction {
    Close,
    Check,
    Install,
}

/// Update state owned by the window: background check/install threads, the update window and the
/// top-bar button state.
pub struct State {
    pub open: bool,
    check: CheckState,
    install: InstallState,
    asset: Option<Asset>,
    known_url: Option<String>,
    auto_checked: bool,
    check_rx: Option<Receiver<CheckResult>>,
    install_rx: Option<Receiver<WorkerEvent>>,
    dirty: Arc<AtomicBool>,
}

impl Default for State {
    fn default() -> Self {
        State {
            open: false,
            check: CheckState::Idle,
            install: InstallState::Idle,
            asset: None,
            known_url: None,
            auto_checked: false,
            check_rx: None,
            install_rx: None,
            dirty: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl State {
    /// Silent startup check: runs once, only when enabled; failures and "up to date" stay hidden.
    pub fn auto_check(&mut self, ctx: &egui::Context, enabled: bool) {
        if self.auto_checked {
            return;
        }
        self.auto_checked = true;
        if enabled && !cfg!(test) {
            self.start_check(ctx);
        }
    }

    /// Opens the update window from the top-bar button.
    pub fn open_window(&mut self) {
        self.open = true;
    }

    /// Opens the update window and starts a manual check (Help → Check for updates…).
    pub fn open_and_check(&mut self, ctx: &egui::Context) {
        self.open = true;
        if matches!(self.install, InstallState::Installed { .. }) {
            return;
        }
        if self.check_rx.is_some() || self.install_rx.is_some() {
            return;
        }
        self.start_check(ctx);
    }

    /// Version offered in the top bar, when an update is available and not installed yet.
    pub fn available_version(&self) -> Option<&str> {
        if matches!(self.install, InstallState::Installed { .. }) {
            return None;
        }
        match &self.check {
            CheckState::Available(release) => Some(release.version.as_str()),
            _ => None,
        }
    }

    fn start_check(&mut self, ctx: &egui::Context) {
        if self.check_rx.is_some() {
            return;
        }
        self.check = CheckState::Checking;
        self.install = InstallState::Idle;
        self.asset = None;
        let (tx, rx) = mpsc::channel();
        self.check_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = check_for_update();
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        let Some(asset) = self.asset.clone() else {
            return;
        };
        if self.install_rx.is_some()
            || matches!(
                self.install,
                InstallState::Downloading { .. } | InstallState::Installing
            )
        {
            return;
        }
        self.install = InstallState::Downloading {
            downloaded: 0,
            total: asset.size,
        };
        self.open = true;
        let (tx, rx) = mpsc::channel();
        self.install_rx = Some(rx);
        let dirty = Arc::clone(&self.dirty);
        let ctx_progress = ctx.clone();
        let ctx_done = ctx.clone();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let mut on_progress = |progress: Progress| {
                let _ = progress_tx.send(WorkerEvent::Progress(progress));
                ctx_progress.request_repaint();
            };
            let result = download_and_install(&asset, &dirty, &mut on_progress);
            let _ = tx.send(WorkerEvent::Done(result));
            ctx_done.request_repaint();
        });
    }

    fn apply_check_result(&mut self, result: CheckResult) {
        match result {
            CheckResult::UpToDate => {
                self.check = CheckState::UpToDate;
                self.asset = None;
                self.known_url = None;
            }
            CheckResult::Available(release) => {
                self.known_url = if release.html_url.trim().is_empty() {
                    None
                } else {
                    Some(release.html_url.clone())
                };
                match select_asset_for_current(&release) {
                    Ok(asset) => {
                        self.asset = Some(asset.clone());
                        self.check = CheckState::Available(release);
                    }
                    Err(error) => {
                        self.asset = None;
                        self.check = CheckState::Error(error);
                    }
                }
            }
            CheckResult::Error(message) => {
                self.check = CheckState::Error(message);
                self.asset = None;
            }
        }
    }

    fn apply_progress(&mut self, progress: Progress) {
        match progress {
            Progress::Download { downloaded, total } => {
                self.install = InstallState::Downloading { downloaded, total };
            }
            Progress::Installing => {
                self.install = InstallState::Installing;
            }
        }
    }

    fn apply_install_result(&mut self, result: Result<Installed, String>, has_unsaved: bool) {
        match result {
            Ok(installed) => {
                self.install = InstallState::Installed {
                    restart_scheduled: installed.restart_scheduled,
                };
                if has_unsaved || !installed.restart_scheduled {
                    self.open = true;
                }
            }
            Err(error) => {
                self.install = InstallState::Failed(error);
                self.open = true;
            }
        }
    }

    /// Polls background threads. Returns `true` when the installed update should close a clean app.
    pub fn poll(&mut self, ctx: &egui::Context, has_unsaved: bool) -> bool {
        self.dirty.store(has_unsaved, Ordering::Relaxed);
        let mut changed = false;
        if self.check_rx.is_some() {
            let mut clear = false;
            let mut result = None;
            if let Some(rx) = &self.check_rx {
                match rx.try_recv() {
                    Ok(value) => {
                        result = Some(value);
                        clear = true;
                    }
                    Err(TryRecvError::Empty) => {
                        ctx.request_repaint_after(Duration::from_millis(100));
                    }
                    Err(TryRecvError::Disconnected) => {
                        result = Some(CheckResult::Error(t(
                            "The update check stopped unexpectedly.",
                        )));
                        clear = true;
                    }
                }
            }
            if clear {
                self.check_rx = None;
            }
            if let Some(value) = result {
                self.apply_check_result(value);
                changed = true;
            }
        }
        if self.install_rx.is_some() {
            loop {
                let next = self.install_rx.as_ref().map(|rx| rx.try_recv());
                match next {
                    Some(Ok(WorkerEvent::Progress(progress))) => {
                        self.apply_progress(progress);
                        changed = true;
                    }
                    Some(Ok(WorkerEvent::Done(result))) => {
                        self.install_rx = None;
                        self.apply_install_result(result, has_unsaved);
                        changed = true;
                        break;
                    }
                    Some(Err(TryRecvError::Empty)) => {
                        ctx.request_repaint_after(Duration::from_millis(100));
                        break;
                    }
                    Some(Err(TryRecvError::Disconnected)) => {
                        self.install_rx = None;
                        self.install = InstallState::Failed(t("The update stopped unexpectedly."));
                        self.open = true;
                        changed = true;
                        break;
                    }
                    None => break,
                }
            }
        }
        if changed {
            ctx.request_repaint();
        }
        !has_unsaved
            && matches!(
                self.install,
                InstallState::Installed {
                    restart_scheduled: true
                }
            )
    }

    fn close_window(&mut self) {
        self.open = false;
        self.reset_failed();
    }

    fn reset_failed(&mut self) {
        if matches!(self.install, InstallState::Failed(_)) {
            self.install = InstallState::Idle;
        }
    }

    /// Draws the "Software update" window.
    pub fn window(&mut self, ctx: &egui::Context, has_unsaved: bool) {
        if !self.open {
            return;
        }
        let mut open = self.open;
        let mut action: Option<WindowAction> = None;
        egui::Window::new(t("Software update"))
            .open(&mut open)
            .resizable(false)
            .default_width(480.0)
            .show(ctx, |ui| {
                ui.label(t(format!("Current version: {}", env!("CARGO_PKG_VERSION"))));
                match &self.check {
                    CheckState::Idle => {
                        if ui.button(t("Check for updates…")).clicked() {
                            action = Some(WindowAction::Check);
                        }
                    }
                    CheckState::Checking => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t("Checking for updates…"));
                        });
                    }
                    CheckState::UpToDate => {
                        ui.label(t(format!(
                            "You are up to date (v{}).",
                            env!("CARGO_PKG_VERSION")
                        )));
                        ui.add_space(6.0);
                        if ui.button(t("Close")).clicked() {
                            action = Some(WindowAction::Close);
                        }
                    }
                    CheckState::Error(message) => {
                        ui.colored_label(error_color(), message);
                        ui.horizontal(|ui| {
                            if ui.button(t("Close")).clicked() {
                                action = Some(WindowAction::Close);
                            }
                            if ui.button(t("Retry")).clicked() {
                                action = Some(WindowAction::Check);
                            }
                            if ui.button(t("Open release page")).clicked() {
                                let url = release_page_url(self.known_url.as_deref());
                                ctx.open_url(egui::OpenUrl::new_tab(url.to_string()));
                            }
                        });
                    }
                    CheckState::Available(release) => {
                        release_body(
                            ui,
                            release,
                            self.asset.as_ref(),
                            &self.install,
                            has_unsaved,
                            &mut action,
                        );
                    }
                }
            });
        self.open = open;
        if !self.open {
            self.reset_failed();
        }
        match action {
            Some(WindowAction::Close) => self.close_window(),
            Some(WindowAction::Check) => {
                self.open = true;
                self.start_check(ctx);
            }
            Some(WindowAction::Install) => self.start_install(ctx),
            None => {}
        }
    }
}

fn error_color() -> Color32 {
    Color32::from_rgb(230, 100, 100)
}

fn ok_color() -> Color32 {
    Color32::from_rgb(140, 190, 120)
}

fn release_body(
    ui: &mut egui::Ui,
    release: &ReleaseInfo,
    asset: Option<&Asset>,
    install: &InstallState,
    has_unsaved: bool,
    action: &mut Option<WindowAction>,
) {
    let version_label = format!("v{}", release.version);
    ui.label(RichText::new(t(format!("Version {} is available", version_label))).strong());
    if !release.name.trim().is_empty() && release.name.trim() != release.tag_name {
        ui.label(RichText::new(&release.name).strong());
    }
    ui.add_space(4.0);
    egui::ScrollArea::vertical()
        .id_salt("update_release_notes")
        .max_height(240.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            if release.body.trim().is_empty() {
                ui.weak(t("No release notes."));
            } else {
                crate::markdown::render(ui, &release.body, crate::theme::current().accent());
            }
        });
    if let Some(asset) = asset {
        let size = match asset.size {
            Some(bytes) if bytes > 0 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
            _ => t("unknown size"),
        };
        let response = ui.label(t(format!("Download: {} ({})", asset.name, size)));
        if let Some(digest) = &asset.digest
            && !digest.trim().is_empty()
        {
            response.on_hover_text(t(format!("Digest: {}", digest)));
        }
    }
    ui.add_space(6.0);
    ui.separator();
    match install {
        InstallState::Idle => {
            ui.horizontal(|ui| {
                if ui.button(t("Download and install")).clicked() {
                    *action = Some(WindowAction::Install);
                }
                if ui.button(t("Open release page")).clicked()
                    && !release.html_url.trim().is_empty()
                {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(release.html_url.clone()));
                }
                if ui.button(t("Later")).clicked() {
                    *action = Some(WindowAction::Close);
                }
            });
        }
        InstallState::Downloading { downloaded, total } => {
            let downloaded = *downloaded;
            let downloaded_text = format!("{:.1} MB", downloaded as f64 / 1_048_576.0);
            if let Some(total) = (*total).filter(|value| *value > 0) {
                let fraction = (downloaded as f32 / total as f32).clamp(0.0, 1.0);
                ui.add(egui::ProgressBar::new(fraction).show_percentage());
                let total_text = format!("{:.1} MB", total as f64 / 1_048_576.0);
                ui.label(t(format!(
                    "Downloading update… {} of {}",
                    downloaded_text, total_text
                )));
            } else {
                ui.add(egui::ProgressBar::new(0.0).animate(true));
                ui.label(t(format!("Downloading update… {}", downloaded_text)));
            }
        }
        InstallState::Installing => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t("Installing…"));
            });
        }
        InstallState::Installed { .. } => {
            let message = if has_unsaved {
                t("Update installed. Save your work and restart the app.")
            } else {
                t("Update installed. Restart CabinetCraft to use it.")
            };
            ui.colored_label(ok_color(), message);
            if ui.button(t("Close")).clicked() {
                *action = Some(WindowAction::Close);
            }
        }
        InstallState::Failed(message) => {
            ui.colored_label(error_color(), message);
            ui.horizontal(|ui| {
                if asset.is_some() && ui.button(t("Retry")).clicked() {
                    *action = Some(WindowAction::Install);
                }
                if ui.button(t("Open release page")).clicked() {
                    let url = release_page_url(Some(&release.html_url));
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url.to_string()));
                }
                if ui.button(t("Close")).clicked() {
                    *action = Some(WindowAction::Close);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    fn temp_dir(label: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cabinetcraft-updater-{label}-{}", unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn serve_once(response: String) -> (String, Receiver<String>, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = channel();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 2048];
            let header_end = loop {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0, "connection closed before headers");
                buf.extend_from_slice(&chunk[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let _ = tx.send(head);
            stream.write_all(response.as_bytes()).unwrap();
            stream.flush().unwrap();
        });
        (format!("http://{addr}/releases"), rx, handle)
    }

    fn http_response(status: &str, extra_headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra_headers}\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn picks_highest_newer_version_including_prereleases() {
        let current = Version::parse("0.28.12").unwrap();
        let json = r#"[
            {"tag_name":"v0.28.12","name":"Same","draft":false,"prerelease":false,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/a","size":10}]},
            {"tag_name":"v0.28.12-rc.1","name":"Older prerelease","draft":false,"prerelease":true,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/a","size":10}]},
            {"tag_name":"v0.28.13","name":"Patch","draft":false,"prerelease":false,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/c","size":10}]},
            {"tag_name":"v0.29.0-rc.1","name":"RC","body":"Notes","html_url":"https://example.invalid/release","draft":false,"prerelease":true,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/d","size":12}]},
            {"tag_name":"v9.9.9","name":"Draft","draft":true,"prerelease":false,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/e","size":10}]},
            {"tag_name":"nightly","name":"Bad tag","draft":false,"prerelease":false,"assets":[]}
        ]"#;
        match evaluate_releases(json, &current, "linux", "x86_64", false) {
            CheckResult::Available(release) => {
                assert_eq!(release.version, "0.29.0-rc.1");
                assert_eq!(release.tag_name, "v0.29.0-rc.1");
                assert!(release.prerelease);
                assert_eq!(release.body, "Notes");
            }
            other => panic!("unexpected {other:?}"),
        }
        let same = r#"[{"tag_name":"v0.28.12","draft":false,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/a"}]}]"#;
        assert_eq!(
            evaluate_releases(same, &current, "linux", "x86_64", false),
            CheckResult::UpToDate
        );
        let rc_current = Version::parse("0.29.0-rc.1").unwrap();
        let rc_next = r#"[{"tag_name":"v0.29.0-rc.2","draft":false,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/a"}]}]"#;
        match evaluate_releases(rc_next, &rc_current, "linux", "x86_64", false) {
            CheckResult::Available(release) => assert_eq!(release.version, "0.29.0-rc.2"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(
            evaluate_releases("not json", &current, "linux", "x86_64", false),
            CheckResult::Error(_)
        ));
    }

    #[test]
    fn picks_assets_for_each_platform() {
        assert_eq!(
            asset_name("linux", "x86_64", false).unwrap(),
            "cabinetcraft-linux-x86_64.tar.gz"
        );
        assert_eq!(
            asset_name("windows", "x86_64", true).unwrap(),
            "cabinetcraft-windows-x86_64.zip"
        );
        assert_eq!(
            asset_name("windows", "x86_64", false).unwrap(),
            "cabinetcraft-windows-x86_64.msi"
        );
        assert_eq!(
            asset_name("macos", "aarch64", false).unwrap(),
            "cabinetcraft-macos-arm64.tar.gz"
        );
        assert_eq!(
            asset_name("macos", "x86_64", false).unwrap(),
            "cabinetcraft-macos-x86_64.tar.gz"
        );
        assert!(asset_name("linux", "aarch64", false).is_err());
        let assets = [
            "cabinetcraft-linux-x86_64.tar.gz",
            "cabinetcraft-windows-x86_64.zip",
            "cabinetcraft-windows-x86_64.msi",
            "cabinetcraft-macos-arm64.tar.gz",
            "cabinetcraft-macos-x86_64.tar.gz",
        ]
        .iter()
        .map(|name| {
            format!(
                r#"{{"name":"{name}","browser_download_url":"https://example.invalid/{name}","size":42}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
        let json = format!(
            r#"[{{"tag_name":"v0.29.0","name":"New","html_url":"https://example.invalid/r","draft":false,"prerelease":true,"assets":[{assets}]}}]"#
        );
        let current = Version::parse("0.28.12").unwrap();
        for (os, arch, portable, expected) in [
            ("linux", "x86_64", false, "cabinetcraft-linux-x86_64.tar.gz"),
            ("windows", "x86_64", true, "cabinetcraft-windows-x86_64.zip"),
            (
                "windows",
                "x86_64",
                false,
                "cabinetcraft-windows-x86_64.msi",
            ),
            ("macos", "aarch64", false, "cabinetcraft-macos-arm64.tar.gz"),
            ("macos", "x86_64", false, "cabinetcraft-macos-x86_64.tar.gz"),
        ] {
            match evaluate_releases(&json, &current, os, arch, portable) {
                CheckResult::Available(release) => {
                    let asset = select_asset(&release, os, arch, portable).unwrap();
                    assert_eq!(asset.name, expected);
                }
                other => panic!("{os} {arch}: unexpected {other:?}"),
            }
        }
        match evaluate_releases(&json, &current, "linux", "aarch64", false) {
            CheckResult::Error(message) => {
                assert!(message.to_ascii_lowercase().contains("not supported"))
            }
            other => panic!("unexpected {other:?}"),
        }
        let linux_only = r#"[{"tag_name":"v0.29.0","draft":false,"assets":[{"name":"cabinetcraft-linux-x86_64.tar.gz","browser_download_url":"https://example.invalid/a"}]}]"#;
        match evaluate_releases(linux_only, &current, "windows", "x86_64", false) {
            CheckResult::Error(message) => {
                let lower = message.to_ascii_lowercase();
                assert!(lower.contains("no compatible"));
                assert!(lower.contains("v0.29.0"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn check_fetches_releases_with_headers() {
        let body = r#"[{"tag_name":"v0.29.0","name":"New","body":"Changes","html_url":"https://github.com/john102594/CabinetCraft-releases/releases/tag/v0.29.0","draft":false,"prerelease":true,"assets":[{"id":77,"name":"cabinetcraft-linux-x86_64.tar.gz","url":"https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/77","browser_download_url":"https://github.com/john102594/CabinetCraft-releases/releases/download/v0.29.0/cabinetcraft-linux-x86_64.tar.gz","size":1234}]}]"#;
        let (url, rx, server) = serve_once(http_response("200 OK", "", body));
        let current = Version::parse("0.28.12").unwrap();
        let result = check_releases_at(
            &url,
            Some("secret-token"),
            &current,
            "linux",
            "x86_64",
            false,
        );
        let request = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        server.join().unwrap();
        let lower = request.to_ascii_lowercase();
        assert!(lower.starts_with("get /releases http/1.1"));
        assert!(lower.contains(&format!(
            "user-agent: cabinetcraft/{}",
            env!("CARGO_PKG_VERSION")
        )));
        assert!(lower.contains("accept: application/vnd.github+json"));
        assert!(lower.contains("authorization: bearer secret-token"));
        match result {
            CheckResult::Available(release) => {
                assert_eq!(release.version, "0.29.0");
                assert_eq!(release.assets[0].size, Some(1234));
                assert_eq!(release.assets[0].id, Some(77));
                assert_eq!(
                    release.assets[0].url.as_deref(),
                    Some(
                        "https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/77"
                    )
                );
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn parses_asset_api_fields_and_chooses_download_request() {
        let json = r#"[{"tag_name":"v0.29.0","name":"New","html_url":"https://example.invalid/r","draft":false,"assets":[{"id":42,"name":"cabinetcraft-linux-x86_64.tar.gz","url":"https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/42","browser_download_url":"https://github.com/john102594/CabinetCraft-releases/releases/download/v0.29.0/cabinetcraft-linux-x86_64.tar.gz","size":1234,"digest":"sha256:abc"}]}]"#;
        let current = Version::parse("0.28.12").unwrap();
        let release = match evaluate_releases(json, &current, "linux", "x86_64", false) {
            CheckResult::Available(release) => release,
            other => panic!("unexpected {other:?}"),
        };
        let asset = &release.assets[0];
        assert_eq!(asset.id, Some(42));
        assert_eq!(
            asset.url.as_deref(),
            Some(
                "https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/42"
            )
        );
        assert_eq!(asset.digest.as_deref(), Some("sha256:abc"));
        let public = choose_download_request(asset, None);
        assert_eq!(public.url, asset.browser_download_url);
        assert_eq!(public.accept, "application/octet-stream");
        assert!(!public.authenticated);
        let private = choose_download_request(asset, Some("secret-token"));
        assert_eq!(
            private.url,
            "https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/42"
        );
        assert_eq!(private.accept, "application/octet-stream");
        assert!(private.authenticated);
        let blank_token = choose_download_request(asset, Some("   "));
        assert!(!blank_token.authenticated);
        assert_eq!(blank_token.url, asset.browser_download_url);
        let id_only = Asset {
            url: None,
            ..asset.clone()
        };
        let by_id = choose_download_request(&id_only, Some("secret-token"));
        assert_eq!(
            by_id.url,
            "https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/42"
        );
        assert!(by_id.authenticated);
        let browser_only = Asset {
            url: None,
            id: None,
            ..asset.clone()
        };
        let fallback = choose_download_request(&browser_only, Some("secret-token"));
        assert_eq!(fallback.url, browser_only.browser_download_url);
        assert!(!fallback.authenticated);
    }

    #[test]
    fn check_explains_not_found_and_rate_limit() {
        let current = Version::parse("0.28.12").unwrap();
        let (url, _rx, server) = serve_once(http_response("404 Not Found", "", "{}"));
        let result = check_releases_at(&url, None, &current, "linux", "x86_64", false);
        server.join().unwrap();
        match result {
            CheckResult::Error(message) => {
                assert!(message.contains("404"));
                assert!(message.contains("release repository"));
                assert!(!message.contains("CABINETCRAFT_GITHUB_TOKEN"));
            }
            other => panic!("unexpected {other:?}"),
        }
        let (url, _rx, server) = serve_once(http_response(
            "403 Forbidden",
            "X-RateLimit-Remaining: 0\r\n",
            r#"{"message":"API rate limit exceeded"}"#,
        ));
        let result = check_releases_at(&url, None, &current, "linux", "x86_64", false);
        server.join().unwrap();
        match result {
            CheckResult::Error(message) => {
                assert!(message.contains("403"));
                assert!(message.to_ascii_lowercase().contains("rate limit"));
                assert!(!message.contains("CABINETCRAFT_GITHUB_TOKEN"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    fn octal_field(field: &mut [u8], value: u64) {
        let text = format!("{:0width$o}", value, width = field.len() - 1);
        field[..text.len()].copy_from_slice(text.as_bytes());
    }

    fn tar_header(name: &str, size: u64, typeflag: u8) -> [u8; 512] {
        let mut block = [0u8; 512];
        block[..name.len()].copy_from_slice(name.as_bytes());
        octal_field(&mut block[100..108], 0o755);
        octal_field(&mut block[108..116], 0);
        octal_field(&mut block[116..124], 0);
        octal_field(&mut block[124..136], size);
        octal_field(&mut block[136..148], 0);
        block[148..156].fill(b' ');
        block[156] = typeflag;
        block[257..263].copy_from_slice(b"ustar\0");
        block[263..265].copy_from_slice(b"00");
        let sum: u32 = block.iter().map(|&byte| u32::from(byte)).sum();
        let checksum = format!("{sum:06o}\0 ");
        block[148..156].copy_from_slice(checksum.as_bytes());
        block
    }

    fn tar_entry(out: &mut Vec<u8>, name: &str, data: &[u8], typeflag: u8) {
        out.extend_from_slice(&tar_header(name, data.len() as u64, typeflag));
        out.extend_from_slice(data);
        let padding = (512 - (data.len() % 512)) % 512;
        out.extend(std::iter::repeat_n(0u8, padding));
    }

    fn build_tar(entries: &[(&str, &[u8], u8)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (name, data, typeflag) in entries {
            tar_entry(&mut out, name, data, *typeflag);
        }
        out.extend(std::iter::repeat_n(0u8, 1024));
        out
    }

    fn gzip(data: &[u8]) -> Vec<u8> {
        use flate2::Compression;
        use flate2::write::GzEncoder;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn extracts_tar_gz_binaries_and_rejects_unusual_entries() {
        let big = vec![7u8; 700];
        let tar = build_tar(&[
            ("cabinetcraft-linux-x86_64/", b"", b'5'),
            ("cabinetcraft-linux-x86_64/README.md", b"readme", b'0'),
            ("cabinetcraft-linux-x86_64/cabinetcraft", b"NEW-MAIN", b'0'),
            ("cabinetcraft-linux-x86_64/cabinetcraft-render", &big, b'0'),
            ("cabinetcraft-linux-x86_64/other", b"ignored", b'0'),
        ]);
        let binaries = extract_tar_gz(&gzip(&tar)[..]).unwrap();
        assert_eq!(binaries.main, b"NEW-MAIN");
        assert_eq!(binaries.render.as_deref(), Some(big.as_slice()));
        assert!(binaries.console.is_none());
        let missing = build_tar(&[("cabinetcraft-linux-x86_64/README.md", b"readme", b'0')]);
        assert!(extract_tar_gz(&gzip(&missing)[..]).is_err());
        for bad in [
            "../evil",
            "/etc/cabinetcraft",
            "cabinetcraft-linux-x86_64/../../cabinetcraft",
            "cabinetcraft-linux-x86_64\\cabinetcraft",
        ] {
            let evil = build_tar(&[
                (bad, b"bad", b'0'),
                ("cabinetcraft-linux-x86_64/cabinetcraft", b"MAIN", b'0'),
            ]);
            assert!(
                extract_tar_gz(&gzip(&evil)[..]).is_err(),
                "unsafe path accepted: {bad}"
            );
        }
        let main_only = build_tar(&[("cabinetcraft-linux-x86_64/cabinetcraft", b"MAIN", b'0')]);
        let binaries = extract_tar_gz(&gzip(&main_only)[..]).unwrap();
        assert_eq!(binaries.main, b"MAIN");
        assert!(binaries.render.is_none());
    }

    #[test]
    fn extracts_zip_binaries_and_rejects_traversal() {
        use zip::write::SimpleFileOptions;
        let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        writer
            .start_file("cabinetcraft-windows-x86_64/README.md", options)
            .unwrap();
        writer.write_all(b"readme").unwrap();
        writer
            .start_file("cabinetcraft-windows-x86_64/cabinetcraft.exe", options)
            .unwrap();
        writer.write_all(b"WIN-MAIN").unwrap();
        writer
            .start_file(
                "cabinetcraft-windows-x86_64/cabinetcraft-render.exe",
                options,
            )
            .unwrap();
        writer.write_all(b"WIN-RENDER").unwrap();
        writer
            .start_file("cabinetcraft-windows-x86_64/cabinetcraft.com", options)
            .unwrap();
        writer.write_all(b"WIN-CONSOLE").unwrap();
        let cursor = writer.finish().unwrap();
        let bytes = cursor.into_inner();
        let binaries = extract_zip(&bytes).unwrap();
        assert_eq!(binaries.main, b"WIN-MAIN");
        assert_eq!(binaries.render.as_deref(), Some(&b"WIN-RENDER"[..]));
        assert_eq!(binaries.console.as_deref(), Some(&b"WIN-CONSOLE"[..]));

        let mut missing = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        missing
            .start_file("cabinetcraft-windows-x86_64/README.md", options)
            .unwrap();
        missing.write_all(b"readme").unwrap();
        let cursor = missing.finish().unwrap();
        assert!(extract_zip(&cursor.into_inner()).is_err());

        let mut evil = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        if evil.start_file("../evil", options).is_ok() {
            evil.write_all(b"x").unwrap();
            evil.start_file("cabinetcraft.exe", options).unwrap();
            evil.write_all(b"MAIN").unwrap();
            let cursor = evil.finish().unwrap();
            assert!(extract_zip(&cursor.into_inner()).is_err());
        }
    }

    #[test]
    fn downloads_require_https() {
        let dir = temp_dir("https");
        let path = dir.join("asset.bin");
        let asset = Asset {
            id: None,
            name: "cabinetcraft-linux-x86_64.tar.gz".into(),
            url: None,
            browser_download_url: "http://example.invalid/a".into(),
            size: Some(10),
            digest: None,
        };
        assert!(download_asset_to(&asset, &path, &mut |_, _| {}).is_err());
        assert!(is_https_url("HTTPS://api.github.com/x"));
        assert!(is_https_url("https://api.github.com/x"));
        assert!(!is_https_url("http://api.github.com/x"));
        assert!(!is_https_url("file:///tmp/x"));
        assert_eq!(
            release_page_url(Some("https://example.invalid/tag")),
            "https://example.invalid/tag"
        );
        assert_eq!(release_page_url(Some("  ")), RELEASES_PAGE);
        assert_eq!(release_page_url(None), RELEASES_PAGE);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn replaces_unix_binaries_atomically() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("unix");
        fs::write(dir.join("cabinetcraft"), b"OLD-MAIN").unwrap();
        fs::write(dir.join("cabinetcraft-render"), b"OLD-RENDER").unwrap();
        let binaries = Binaries {
            main: b"NEW-MAIN".to_vec(),
            render: Some(b"NEW-RENDER".to_vec()),
            console: None,
        };
        replace_unix_binaries(&dir, &binaries).unwrap();
        assert_eq!(fs::read(dir.join("cabinetcraft")).unwrap(), b"NEW-MAIN");
        assert_eq!(
            fs::read(dir.join("cabinetcraft-render")).unwrap(),
            b"NEW-RENDER"
        );
        for name in ["cabinetcraft", "cabinetcraft-render"] {
            let mode = fs::metadata(dir.join(name)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755, "{name}");
        }
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "temporary files left: {names:?}");
        let main_only = Binaries {
            main: b"NEWER".to_vec(),
            render: None,
            console: None,
        };
        replace_unix_binaries(&dir, &main_only).unwrap();
        assert_eq!(fs::read(dir.join("cabinetcraft")).unwrap(), b"NEWER");
        assert_eq!(
            fs::read(dir.join("cabinetcraft-render")).unwrap(),
            b"NEW-RENDER"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn detects_homebrew_managed_paths() {
        assert!(is_homebrew_managed_path(Path::new(
            "/home/linuxbrew/.linuxbrew/Cellar/cabinetcraft/0.28.12/bin/cabinetcraft"
        )));
        assert!(is_homebrew_managed_path(Path::new(
            "/usr/local/Cellar/cabinetcraft/0.28.12/bin/cabinetcraft"
        )));
        assert!(is_homebrew_managed_path(Path::new(
            "/opt/homebrew/Caskroom/cabinetcraft/0.28.12/cabinetcraft"
        )));
        assert!(is_homebrew_managed_path(Path::new(
            "/opt/homebrew/bin/cabinetcraft"
        )));
        assert!(!is_homebrew_managed_path(Path::new(
            "/usr/bin/cabinetcraft"
        )));
        assert!(!is_homebrew_managed_path(Path::new(
            "/home/me/.local/bin/cabinetcraft"
        )));
        assert!(!is_homebrew_managed_path(Path::new(
            "target/release/cabinetcraft"
        )));
        assert!(!is_homebrew_managed_path(Path::new(
            "/home/me/myhomebrewstuff/bin/cabinetcraft"
        )));
        assert!(!is_homebrew_managed_path(Path::new(
            "/home/me/Cellar/cabinetcraft"
        )));
        assert!(!is_homebrew_managed_path(Path::new(
            "/usr/local/bin/Cellar"
        )));
        for (path, os) in [
            (
                "/opt/homebrew/Cellar/cabinetcraft/0.28.12/bin/cabinetcraft",
                "macos",
            ),
            (
                "/home/linuxbrew/.linuxbrew/Cellar/cabinetcraft/0.28.12/bin/cabinetcraft",
                "linux",
            ),
        ] {
            let error = unix_install_dir_for(Path::new(path), os).unwrap_err();
            assert!(error.contains("brew upgrade"), "{error}");
        }
    }

    #[test]
    fn empty_release_list_is_up_to_date() {
        let current = Version::parse("0.28.12").unwrap();
        assert_eq!(
            evaluate_releases("[]", &current, "linux", "x86_64", false),
            CheckResult::UpToDate
        );
        let drafts = r#"[{"tag_name":"v0.29.0","name":"Draft","draft":true,"assets":[]}]"#;
        assert_eq!(
            evaluate_releases(drafts, &current, "linux", "x86_64", false),
            CheckResult::UpToDate
        );
        let (url, _rx, server) = serve_once(http_response("200 OK", "", "[]"));
        let result = check_releases_at(&url, None, &current, "linux", "x86_64", false);
        server.join().unwrap();
        assert_eq!(result, CheckResult::UpToDate);
    }

    #[test]
    fn recognizes_macos_bundle_and_program_files_paths() {
        assert!(is_macos_bundle_exe(Path::new(
            "/Applications/CabinetCraft.app/Contents/MacOS/cabinetcraft"
        )));
        assert!(!is_macos_bundle_exe(Path::new(
            "/usr/local/bin/cabinetcraft"
        )));
        assert!(!is_macos_bundle_exe(Path::new(
            "/Applications/Other.app/Contents/MacOS/cabinetcraft"
        )));
        assert!(under_program_files_in(
            Path::new(r"C:\Program Files\CabinetCraft\cabinetcraft.exe"),
            &[]
        ));
        assert!(under_program_files_in(
            Path::new(r"C:\Program Files (x86)\CabinetCraft"),
            &[]
        ));
        assert!(!under_program_files_in(
            Path::new(r"C:\Users\me\Portable\cabinetcraft.exe"),
            &[]
        ));
        let roots = vec![r"D:\Applications".to_string()];
        assert!(under_program_files_in(
            Path::new(r"d:\applications\CabinetCraft"),
            &roots
        ));
        assert!(!under_program_files_in(
            Path::new(r"D:\Applications2\CabinetCraft"),
            &roots
        ));
    }

    #[test]
    fn replaces_portable_windows_binaries_and_cleans_old() {
        let dir = temp_dir("windows");
        fs::write(dir.join("cabinetcraft.exe"), b"OLD-MAIN").unwrap();
        fs::write(dir.join("cabinetcraft-render.exe"), b"OLD-RENDER").unwrap();
        fs::write(dir.join("cabinetcraft.com"), b"OLD-CONSOLE").unwrap();
        fs::write(dir.join("notes.txt"), b"keep").unwrap();
        let binaries = Binaries {
            main: b"NEW-MAIN".to_vec(),
            render: Some(b"NEW-RENDER".to_vec()),
            console: Some(b"NEW-CONSOLE".to_vec()),
        };
        let old_files = replace_windows_binaries(&dir, &binaries, 4242).unwrap();
        assert_eq!(old_files.len(), 3);
        assert_eq!(fs::read(dir.join("cabinetcraft.exe")).unwrap(), b"NEW-MAIN");
        assert_eq!(
            fs::read(dir.join("cabinetcraft-render.exe")).unwrap(),
            b"NEW-RENDER"
        );
        assert_eq!(
            fs::read(dir.join("cabinetcraft.com")).unwrap(),
            b"NEW-CONSOLE"
        );
        assert!(dir.join("cabinetcraft.exe.old-4242").exists());
        cleanup_old_in(&dir);
        assert!(!dir.join("cabinetcraft.exe.old-4242").exists());
        assert!(!dir.join("cabinetcraft-render.exe.old-4242").exists());
        assert!(!dir.join("cabinetcraft.com.old-4242").exists());
        assert!(dir.join("cabinetcraft.exe").exists());
        assert!(dir.join("notes.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn relaunch_and_installer_scripts_include_paths_and_pid() {
        let unix = relaunch_script_unix(1234, Path::new("/opt/Cabinet Craft/cabinetcraft"));
        assert!(unix.contains("1234"));
        assert!(unix.contains("/opt/Cabinet Craft/cabinetcraft"));
        assert!(unix.contains("kill -0"));
        let escaped = relaunch_script_unix(77, Path::new("/tmp/it's/cabinetcraft"));
        assert!(escaped.contains(r"'\''"));
        let old = PathBuf::from(r"C:\Program Files\CabinetCraft\cabinetcraft.exe.old-4321");
        let win = relaunch_script_windows(
            4321,
            Path::new(r"C:\Program Files\CabinetCraft\cabinetcraft.exe"),
            &[old],
        );
        assert!(win.contains("4321"));
        assert!(win.contains(r"C:\Program Files\CabinetCraft\cabinetcraft.exe"));
        assert!(win.contains(".old-4321"));
        assert!(win.contains("Wait-Process"));
        assert!(win.contains("Start-Process"));
        assert!(win.contains("Remove-Item"));
        let msi = msi_install_script(Path::new(r"C:\Users\O'Brien\cabinetcraft.msi"));
        assert!(msi.contains("msiexec.exe"));
        assert!(msi.contains("/passive"));
        assert!(msi.contains("/norestart"));
        assert!(msi.contains("RunAs"));
        assert!(msi.contains(r#""C:\Users\O''Brien\cabinetcraft.msi""#));
        assert!(msi.contains("-Wait"));
        assert!(msi.contains("-PassThru"));
    }

    #[test]
    fn state_closes_clean_install_only() {
        let asset = Asset {
            id: None,
            name: "cabinetcraft-linux-x86_64.tar.gz".into(),
            url: None,
            browser_download_url: "https://example.invalid/a".into(),
            size: Some(10),
            digest: None,
        };
        let release = ReleaseInfo {
            version: "0.29.0".into(),
            tag_name: "v0.29.0".into(),
            name: "Release".into(),
            body: String::new(),
            html_url: "https://example.invalid/r".into(),
            prerelease: true,
            assets: vec![asset],
        };
        let mut state = State::default();
        state.apply_check_result(CheckResult::Available(release));
        assert_eq!(state.available_version(), Some("0.29.0"));
        state.apply_install_result(
            Ok(Installed {
                restart_scheduled: true,
            }),
            false,
        );
        assert_eq!(state.available_version(), None);
        let ctx = egui::Context::default();
        assert!(state.poll(&ctx, false));
        assert!(!state.poll(&ctx, true));
    }

    #[test]
    fn failed_install_keeps_release_available_for_retry() {
        let asset = Asset {
            id: Some(9),
            name: "cabinetcraft-linux-x86_64.tar.gz".into(),
            url: Some(
                "https://api.github.com/repos/john102594/CabinetCraft-releases/releases/assets/9"
                    .into(),
            ),
            browser_download_url: "https://example.invalid/a".into(),
            size: Some(10),
            digest: None,
        };
        let release = ReleaseInfo {
            version: "0.29.0".into(),
            tag_name: "v0.29.0".into(),
            name: "Release".into(),
            body: String::new(),
            html_url: "https://example.invalid/r".into(),
            prerelease: true,
            assets: vec![asset],
        };
        let mut state = State::default();
        state.apply_check_result(CheckResult::Available(release));
        state.apply_install_result(Err("disk full".into()), false);
        assert!(state.open);
        assert!(state.asset.is_some());
        assert!(matches!(state.install, InstallState::Failed(_)));
        assert_eq!(state.available_version(), Some("0.29.0"));
        let ctx = egui::Context::default();
        assert!(!state.poll(&ctx, false));
        state.close_window();
        assert_eq!(state.install, InstallState::Idle);
        assert!(!state.open);
    }
}
