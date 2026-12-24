//! Tells the user that a newer VoiceWeave was published. It only asks the public
//! repository on GitHub for the newest version number, at most once a day, and never
//! downloads or installs anything: the user opens the download page. Nothing about the
//! user, the recordings or the texts is sent. Off with the `check_updates` setting.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};

const HOST: &str = "api.github.com";
const LATEST: &str = "/repos/tino-planetarian/VoiceWeave-public/releases/latest";
/// The page the button opens. Fixed, never taken from the answer.
pub const DOWNLOAD_URL: &str =
    "https://github.com/tino-planetarian/VoiceWeave-public/releases/latest";
const DAY: u64 = 24 * 60 * 60;
/// Starting up (Windows and the recognizer) comes first.
const FIRST_LOOK: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Kept across restarts, so that restarting does not ask again the same day.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    /// Unix seconds of the last answered question.
    checked_at: u64,
    /// The newest published version ("0.3.28").
    latest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateStatus {
    pub current: &'static str,
    /// The published version, only when it is newer than this one.
    pub newer: Option<String>,
}

fn version(text: &str) -> Option<(u64, u64, u64)> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split('.').map(|part| part.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

fn newer(current: &str, latest: Option<&str>) -> Option<String> {
    let latest = version(latest?)?;
    (latest > version(current)?).then(|| format!("{}.{}.{}", latest.0, latest.1, latest.2))
}

/// The version of GitHub's newest release, once its installer is there to download.
fn published(answer: &serde_json::Value) -> Option<String> {
    let (major, minor, patch) = version(answer["tag_name"].as_str()?)?;
    let has_installer = answer["assets"].as_array()?.iter().any(|asset| {
        asset["name"]
            .as_str()
            .is_some_and(|name| name.ends_with("-setup.exe"))
    });
    has_installer.then(|| format!("{major}.{minor}.{patch}"))
}

/// A clock set back does not stop the checks.
fn due(known: &Known, now: u64) -> bool {
    now < known.checked_at || now - known.checked_at >= DAY
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

fn path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_local_data_dir().ok()?;
    Some(dir.join("update-check.json"))
}

fn load(path: &Path) -> Known {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn wanted(app: &AppHandle) -> bool {
    // Settings that cannot be read: do not go online.
    app.state::<crate::settings::SettingsStore>()
        .load()
        .is_ok_and(|loaded| loaded.into_settings().check_updates)
}

pub fn status(app: &AppHandle) -> UpdateStatus {
    let current = env!("CARGO_PKG_VERSION");
    let latest = wanted(app)
        .then(|| path(app))
        .flatten()
        .and_then(|path| load(&path).latest);
    UpdateStatus {
        current,
        newer: newer(current, latest.as_deref()),
    }
}

/// One question to GitHub. No answer (offline) leaves the last one as it was, and it is
/// asked again an hour later; any answer counts for the day.
fn check(path: &Path) {
    let mut known = load(path);
    if !due(&known, now()) {
        return;
    }
    let answer = crate::cloud::https(
        HOST,
        "GET",
        LATEST,
        &[("Accept", "application/vnd.github+json")],
        None,
        Duration::from_secs(15),
    );
    let Ok((status, body)) = answer else {
        return;
    };
    known.checked_at = now();
    if let Some(latest) = (status == 200)
        .then(|| serde_json::from_slice(&body).ok())
        .flatten()
        .as_ref()
        .and_then(published)
    {
        known.latest = Some(latest);
    }
    if let Ok(bytes) = serde_json::to_vec(&known) {
        let _ = std::fs::write(path, bytes);
    }
}

/// Look now and then in the background; `found` runs with each status that has news.
pub fn start(app: AppHandle, found: impl Fn(&str) + Send + 'static) {
    std::thread::spawn(move || {
        let Some(path) = path(&app) else { return };
        std::thread::sleep(FIRST_LOOK);
        loop {
            if wanted(&app) {
                check(&path);
                let status = status(&app);
                if let Some(version) = &status.newer {
                    found(version);
                }
                let _ = app.emit("update_status", status);
            }
            std::thread::sleep(LOOK_EVERY);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_version_is_news() {
        assert_eq!(newer("0.3.27", Some("0.3.28")).as_deref(), Some("0.3.28"));
        assert_eq!(newer("0.3.9", Some("0.3.10")).as_deref(), Some("0.3.10"));
        assert_eq!(newer("0.3.28", Some("0.3.28")), None);
        assert_eq!(newer("0.4.0", Some("0.3.28")), None);
        assert_eq!(newer("0.3.27", None), None);
        assert_eq!(newer("0.3.27", Some("next")), None);
        assert!(version(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn a_release_counts_once_its_installer_is_there() {
        let release = |tag: &str, asset: &str| serde_json::json!({"tag_name": tag, "assets": [{"name": asset}]});
        let installer = "VoiceWeave_0.3.28_x64-setup.exe";
        assert_eq!(
            published(&release("v0.3.28", installer)).as_deref(),
            Some("0.3.28")
        );
        assert_eq!(published(&release("v0.3.28", "notes.txt")), None);
        assert_eq!(published(&release("<b>v1</b>", installer)), None);
        assert_eq!(
            published(&serde_json::json!({"message": "Not Found"})),
            None
        );
    }

    #[test]
    fn it_asks_at_most_once_a_day_also_after_a_restart() {
        let path =
            std::env::temp_dir().join(format!("voiceweave-update-{}.json", std::process::id()));
        assert!(due(&load(&path), 1_800_000_000));
        let known = Known {
            checked_at: 1_800_000_000,
            latest: Some("0.3.28".into()),
        };
        std::fs::write(&path, serde_json::to_vec(&known).unwrap()).unwrap();
        let restarted = load(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(restarted, known);
        assert!(!due(&restarted, 1_800_000_000 + DAY - 1));
        assert!(due(&restarted, 1_800_000_000 + DAY));
        assert!(due(&restarted, 1_700_000_000));
    }

    /// Network check. Run with `cargo test github_answers -- --ignored`.
    #[test]
    #[ignore]
    fn github_answers_with_the_published_version() {
        let path =
            std::env::temp_dir().join(format!("voiceweave-update-net-{}.json", std::process::id()));
        check(&path);
        let known = load(&path);
        let _ = std::fs::remove_file(&path);
        assert!(known.latest.is_some());
        assert!(!due(&known, now()));
    }
}
