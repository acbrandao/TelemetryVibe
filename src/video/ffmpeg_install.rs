//! One-click FFmpeg download for systems that don't have it.
//!
//! Downloads a prebuilt FFmpeg into the app's own data folder (no admin rights, nothing installed
//! system-wide); [`super::ffmpeg::locate`] then finds it there. Uses the `curl` and `tar`/`ditto`
//! that ship with Windows 10+, macOS and mainstream Linux, so no HTTP or archive crates are needed.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::ffmpeg::{command, exe};

/// Where FFmpeg builds come from on this platform.
pub struct Source {
    /// Archives to download; together they must contain `ffmpeg` and `ffprobe`.
    pub urls: &'static [&'static str],
    /// Rough total download size, for the prompt.
    pub approx_mb: u32,
    /// Who provides the build, for the prompt.
    pub provider: &'static str,
}

/// The FFmpeg build for this OS and architecture, if one is known.
pub fn source() -> Option<Source> {
    const BTBN: &str = "BtbN/FFmpeg-Builds on GitHub";
    const RIEDL: &str = "ffmpeg.martin-riedl.de";
    let s = |urls, approx_mb, provider| Some(Source { urls, approx_mb, provider });
    if cfg!(all(windows, target_arch = "x86_64")) {
        s(&["https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip"], 90, BTBN)
    } else if cfg!(all(windows, target_arch = "aarch64")) {
        s(&["https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-winarm64-gpl-shared.zip"], 65, BTBN)
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        s(&[
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release/ffmpeg.zip",
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release/ffprobe.zip",
        ], 60, RIEDL)
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        s(&[
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/amd64/release/ffmpeg.zip",
            "https://ffmpeg.martin-riedl.de/redirect/latest/macos/amd64/release/ffprobe.zip",
        ], 65, RIEDL)
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        s(&["https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linux64-gpl.tar.xz"], 65, BTBN)
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        s(&["https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-linuxarm64-gpl.tar.xz"], 55, BTBN)
    } else {
        None
    }
}

/// The folder the downloaded FFmpeg lives in (inside the app's local data folder).
pub fn install_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("net", "TelemetryVibe", "TelemetryVibe")
        .map(|d| d.data_local_dir().join("ffmpeg"))
}

/// Progress reported while installing.
#[derive(Clone, Copy, Debug)]
pub enum Progress {
    /// Bytes downloaded so far and the expected total (0 when unknown), across all archives.
    Downloading { done: u64, total: u64 },
    Extracting,
    Verifying,
}

/// A tool that ships with the OS; prefer the system copy (Git for Windows puts a GNU `tar` on
/// PATH that can't read zip files).
fn system_tool(name: &str) -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let p = Path::new(&root).join("System32").join(exe(name));
        if p.is_file() {
            return p;
        }
    } else {
        for dir in ["/usr/bin", "/bin"] {
            let p = Path::new(dir).join(name);
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from(exe(name))
}

/// Size of the file behind `url` (following redirects), from a HEAD request.
fn remote_size(url: &str) -> u64 {
    let Ok(out) = command(&system_tool("curl"))
        .args(["-sIL", "--max-time", "20", url])
        .stdin(Stdio::null())
        .output()
    else {
        return 0;
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<u64>().ok())?
        })
        .next_back()
        .unwrap_or(0)
}

fn download(
    url: &str,
    to: &Path,
    cancel: &AtomicBool,
    mut on_bytes: impl FnMut(u64),
) -> Result<(), String> {
    let mut child = command(&system_tool("curl"))
        .args(["-fL", "--silent", "--show-error", "--retry", "2", "--connect-timeout", "20", "-o"])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Couldn't start curl to download FFmpeg: {e}"))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Download cancelled.".into());
        }
        on_bytes(std::fs::metadata(to).map(|m| m.len()).unwrap_or(0));
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => {
                let mut err = String::new();
                if let Some(mut e) = child.stderr.take() {
                    use std::io::Read;
                    let _ = e.read_to_string(&mut err);
                }
                return Err(format!("Downloading FFmpeg failed: {}", err.trim()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("Downloading FFmpeg failed: {e}")),
        }
    }
}

fn extract(archive: &Path, into: &Path) -> Result<(), String> {
    std::fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let name = archive.to_string_lossy();
    let mut cmd = if name.ends_with(".zip") && cfg!(target_os = "macos") {
        let mut c = command(&system_tool("ditto"));
        c.args(["-x", "-k"]).arg(archive).arg(into);
        c
    } else if name.ends_with(".zip") && !cfg!(windows) {
        let mut c = command(&system_tool("unzip"));
        c.args(["-q", "-o"]).arg(archive).arg("-d").arg(into);
        c
    } else {
        // Windows' bsdtar reads zip; GNU/BSD tar read .tar.xz.
        let mut c = command(&system_tool("tar"));
        c.arg("-xf").arg(archive).arg("-C").arg(into);
        c
    };
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Couldn't start the archive extractor: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Extracting FFmpeg failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Finds the folder holding `file` anywhere under `dir`.
fn find_dir_with(dir: &Path, file: &str) -> Option<PathBuf> {
    if dir.join(file).is_file() {
        return Some(dir.to_path_buf());
    }
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .find_map(|e| find_dir_with(&e.path(), file))
}

/// Copies every file in `from` (not subfolders) into `to`: the executables plus, for shared
/// Windows builds, the DLLs next to them.
fn copy_files(from: &Path, to: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let is_player = entry.file_name().to_string_lossy().starts_with("ffplay");
        if entry.file_type().map(|t| t.is_file()).unwrap_or(false) && !is_player {
            let target = to.join(entry.file_name());
            std::fs::copy(entry.path(), &target).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755));
            }
        }
    }
    Ok(())
}

/// Downloads and unpacks FFmpeg into [`install_dir`]. Blocking; run it on a worker thread.
/// Returns the folder holding `ffmpeg` and `ffprobe`.
pub fn install(cancel: &AtomicBool, mut on_progress: impl FnMut(Progress)) -> Result<PathBuf, String> {
    let src = source().ok_or("There is no automatic FFmpeg download for this platform. Please install FFmpeg yourself.")?;
    let dest = install_dir().ok_or("Couldn't find the app's data folder.")?;
    let parent = dest.parent().ok_or("Invalid install folder.")?;
    let staging = parent.join("ffmpeg-download");
    remove_dir_retrying(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| format!("Couldn't create {}: {e}", staging.display()))?;
    let result = (|| {
        let sizes: Vec<u64> = src.urls.iter().map(|u| remote_size(u)).collect();
        let total: u64 = sizes.iter().sum();
        let mut before = 0u64;
        let mut archives = Vec::new();
        for (i, url) in src.urls.iter().enumerate() {
            let file_name = url.rsplit('/').next().unwrap_or("ffmpeg.zip");
            let archive = staging.join(format!("{i}-{file_name}"));
            tracing::info!(%url, "downloading FFmpeg");
            download(url, &archive, cancel, |done| {
                on_progress(Progress::Downloading { done: before + done, total })
            })?;
            before += std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(sizes[i]);
            archives.push(archive);
        }
        on_progress(Progress::Extracting);
        let unpacked = staging.join("unpacked");
        for a in &archives {
            extract(a, &unpacked)?;
        }
        let new_dir = staging.join("bin");
        std::fs::create_dir_all(&new_dir).map_err(|e| e.to_string())?;
        for tool in ["ffmpeg", "ffprobe"] {
            let dir = find_dir_with(&unpacked, &exe(tool))
                .ok_or_else(|| format!("The FFmpeg download didn't contain {}.", exe(tool)))?;
            copy_files(&dir, &new_dir)?;
        }
        // Move into place before running anything: Windows keeps a just-run exe locked for a moment.
        remove_dir_retrying(&dest);
        std::fs::rename(&new_dir, &dest)
            .or_else(|_| {
                std::fs::create_dir_all(&dest)?;
                copy_files(&new_dir, &dest).map_err(std::io::Error::other)
            })
            .map_err(|e| format!("Couldn't move FFmpeg into {}: {e}", dest.display()))?;
        on_progress(Progress::Verifying);
        if !super::ffmpeg::runs(&dest.join(exe("ffmpeg"))) {
            remove_dir_retrying(&dest);
            return Err("The downloaded FFmpeg doesn't run on this computer.".to_string());
        }
        tracing::info!(dir = %dest.display(), "FFmpeg installed");
        Ok(dest.clone())
    })();
    remove_dir_retrying(&staging);
    result
}

/// Removes a folder, retrying briefly while antivirus scanners or a just-exited process hold files.
fn remove_dir_retrying(dir: &Path) {
    for _ in 0..10 {
        if !dir.exists() || std::fs::remove_dir_all(dir).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    tracing::warn!(dir = %dir.display(), "couldn't remove folder");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_source_for_desktop_platforms() {
        if cfg!(any(windows, target_os = "macos", target_os = "linux"))
            && cfg!(any(target_arch = "x86_64", target_arch = "aarch64"))
        {
            let s = source().expect("source");
            assert!(!s.urls.is_empty());
        }
    }

    #[test]
    fn finds_nested_binary_dir() {
        let root = std::env::temp_dir().join(format!("tv-ffi-test-{}", std::process::id()));
        let nested = root.join("ffmpeg-build").join("bin");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join(exe("ffmpeg")), b"").unwrap();
        assert_eq!(find_dir_with(&root, &exe("ffmpeg")), Some(nested));
        let _ = std::fs::remove_dir_all(&root);
    }
}
