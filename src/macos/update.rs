//! Self-update from the GitHub releases, with the tools that macOS ships.
//! `latest` and `stage` block; `swap` is quick and runs on the main thread, so
//! Quit cannot interrupt it.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

const REPO: &str = "12fdk/mcpui";

/// What an update must be signed as: this app, by our Developer ID team. This,
/// not the download, is what makes an update trusted.
const REQUIREMENT: &str = "=identifier \"dk.12f.mcpui\" and anchor apple generic \
    and certificate 1[field.1.2.840.113635.100.6.2.6] exists \
    and certificate leaf[field.1.2.840.113635.100.6.1.13] exists \
    and certificate leaf[subject.OU] = \"9643M8PZU4\"";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u64, u64, u64);

impl Version {
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("package version is x.y.z")
    }

    /// Strict `x.y.z`, with an optional leading `v`.
    fn parse(s: &str) -> Option<Self> {
        let mut parts = s.strip_prefix('v').unwrap_or(s).split('.');
        let mut next = || parts.next()?.parse().ok();
        let v = Self(next()?, next()?, next()?);
        parts.next().is_none().then_some(v)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The .app this process runs from. None under `cargo run`.
pub fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

/// The latest published release (drafts and pre-releases do not count).
pub fn latest() -> Result<Version> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    release_version(&run(curl("30").arg(url))?)
}

fn release_version(json: &str) -> Result<Version> {
    let release: serde_json::Value = serde_json::from_str(json)?;
    release["tag_name"]
        .as_str()
        .and_then(Version::parse)
        .context("unexpected answer from GitHub")
}

/// Download version `v`, check it, and put it next to `bundle`, ready for `swap`.
pub fn stage(v: Version, bundle: &Path) -> Result<()> {
    let tmp = PathBuf::from(run(Command::new("/usr/bin/mktemp").arg("-d"))?);
    let result = download_and_stage(v, bundle, &tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(staged(bundle));
    }
    result
}

fn download_and_stage(v: Version, bundle: &Path, tmp: &Path) -> Result<()> {
    let dmg = tmp.join("MCPUI.dmg");
    let mount = tmp.join("mount");
    let staged = staged(bundle);
    let url = format!("https://github.com/{REPO}/releases/download/v{v}/MCPUI-{v}.dmg");
    run(curl("600").arg("--output").arg(&dmg).arg(url))?;

    let _ = std::fs::remove_dir_all(&staged);
    run(Command::new("/usr/bin/hdiutil")
        .args(["attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint"])
        .arg(&mount)
        .arg(&dmg))?;
    let copied = run(Command::new("/usr/bin/ditto")
        .arg(mount.join("MCPUI.app"))
        .arg(&staged));
    let _ = run(Command::new("/usr/bin/hdiutil")
        .args(["detach", "-quiet", "-force"])
        .arg(&mount));
    copied?;
    verify(&staged, v)
}

/// The version is checked too, so an old signed build cannot pose as a new one.
fn verify(app: &Path, v: Version) -> Result<()> {
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", "-R", REQUIREMENT])
        .arg(app))?;
    let found = run(Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw"])
        .arg(app.join("Contents/Info.plist")))?;
    ensure!(found == v.to_string(), "expected {v}, got {found}");
    Ok(())
}

/// Replace `bundle` with the staged app. Puts the old one back on failure.
pub fn swap(bundle: &Path) -> Result<()> {
    let old = bundle.with_file_name(".MCPUI-old.app");
    let _ = std::fs::remove_dir_all(&old);
    std::fs::rename(bundle, &old)?;
    if let Err(e) = std::fs::rename(staged(bundle), bundle) {
        std::fs::rename(&old, bundle)?;
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(())
}

/// Same folder as the app, so the swap is a rename on one volume.
fn staged(bundle: &Path) -> PathBuf {
    bundle.with_file_name(".MCPUI-update.app")
}

fn curl(max_secs: &str) -> Command {
    let mut c = Command::new("/usr/bin/curl");
    // -q: ignore ~/.curlrc.
    c.args(["-q", "-fsSL", "--proto", "=https", "--max-time", max_secs]);
    c
}

/// Run to the end and return trimmed stdout, or stderr as the error.
fn run(cmd: &mut Command) -> Result<String> {
    let out = cmd.output()?;
    if !out.status.success() {
        let tool = Path::new(cmd.get_program()).file_name().unwrap_or_default();
        bail!(
            "{}: {}",
            tool.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("v0.1.10") > v("0.1.9"));
        assert!(v("1.0.0") > v("0.9.9"));
        assert_eq!(v("v0.1.4"), v("0.1.4"));
        assert_eq!(v("v0.1.4").to_string(), "0.1.4");
        for bad in [
            "",
            "v1",
            "1.2",
            "1.2.3.4",
            "1.2.3-beta",
            "1.2.x",
            "../1.2.3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        Version::current();
    }

    #[test]
    fn reads_the_tag_from_the_release() {
        let v = release_version(r#"{"tag_name":"v1.2.3","name":"MCPUI 1.2.3"}"#).unwrap();
        assert_eq!(v, Version(1, 2, 3));
        assert!(release_version(r#"{"message":"Not Found"}"#).is_err());
        assert!(release_version("<html>").is_err());
    }

    #[test]
    fn verify_refuses_an_app_from_another_signer() {
        let app = Path::new("/System/Applications/Calculator.app");
        let err = verify(app, Version(1, 0, 0)).unwrap_err().to_string();
        assert!(err.contains("requirement"), "{err}");
    }

    #[test]
    fn swap_replaces_the_app_or_keeps_the_old_one() {
        let dir = std::env::temp_dir().join(format!("mcpui-swap-{}", std::process::id()));
        let app = dir.join("MCPUI.app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("v"), "old").unwrap();

        assert!(swap(&app).is_err(), "nothing staged");
        assert_eq!(std::fs::read_to_string(app.join("v")).unwrap(), "old");

        std::fs::create_dir_all(staged(&app)).unwrap();
        std::fs::write(staged(&app).join("v"), "new").unwrap();
        swap(&app).unwrap();
        assert_eq!(std::fs::read_to_string(app.join("v")).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no leftovers");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
