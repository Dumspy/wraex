//! The update check: upstream's `AppUpdater.ts` runs electron-updater.
//!
//! Wraex splits that job in two (Dumspy/wraex#110). The launcher at the install root is the
//! one that updates: it downloads a newer release's zip, verifies it and unpacks it beside the
//! running version ([`download`], [`layout`]). The app only checks whether a newer release
//! exists, through the [`source::ReleaseSource`] trait ([`check_source`]) or the app's
//! [`Transport`] ([`check`]), and offers a restart into it.
//!
//! [`UpdateInfo`] mirrors the `UpdateInfo` union of `ipc/types.ts`. An update the app can
//! restart into is an [`UpdateInfo::UpdateAvailable`] with no [`NoDownloadReason`]; anything
//! else only says a newer release exists.

pub mod download;
pub mod layout;
pub mod source;

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::trade::api::{HttpRequest, Method, Transport};
use crate::trade::rate_limit::Millis;

use self::source::{Release, ReleaseSource};

/// The update API's host. Not part of [`crate::trade::api::ALLOWED_HOSTS`].
pub const UPDATE_HOST: &str = "api.github.com";

/// The hosts a release asset download may start at.
///
/// A `browser_download_url` is on `github.com`, which redirects to
/// `release-assets.githubusercontent.com` or
/// `objects.githubusercontent.com`; the transport follows that hop itself and checks the
/// target against its asset hosts, and the SHA-256 still has to match the digest the
/// release API announced. That catches a corrupt or swapped file, not a compromised
/// release (the digest comes from the same API, and the release zips are unsigned).
pub const DOWNLOAD_HOSTS: &[&str] = &["github.com"];

/// The hosts GitHub redirects a release download to.
///
/// A `browser_download_url` on `github.com` answers with
/// `release-assets.githubusercontent.com`, or with `objects.githubusercontent.com` for
/// older uploads. The shared agent never follows a redirect, so
/// [`crate::updates::source::Fetch`] follows this one hop itself and checks its target.
pub const ASSET_REDIRECT_HOSTS: &[&str] = &["release-assets.githubusercontent.com", "objects.githubusercontent.com"];

/// A download answers with one redirect; the bound only stops a redirect loop.
pub const MAX_DOWNLOAD_REDIRECTS: usize = 5;

/// Whether a release download may send to `host`. The first request starts at a release
/// host ([`DOWNLOAD_HOSTS`], plus [`UPDATE_HOST`]); a redirect may also land on one of
/// GitHub's asset hosts.
pub fn download_host_allowed(host: &str, redirected: bool) -> bool {
    DOWNLOAD_HOSTS.contains(&host) || host == UPDATE_HOST || (redirected && ASSET_REDIRECT_HOSTS.contains(&host))
}

/// How often upstream checks (`setInterval`, 16 hours).
pub const CHECK_INTERVAL_MS: u64 = 16 * 60 * 60 * 1000;

/// Why Wraex cannot download an update itself (`noDownloadReason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoDownloadReason {
    NotSupported,
    DisabledByFlag,
}

/// `UpdateInfo` (`ipc/types.ts`): the state of the update check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum UpdateInfo {
    Initial,
    CheckingForUpdate,
    /// A release newer than the running one. No [`NoDownloadReason`] means the launcher can
    /// install it, so "Restart to update" is possible; otherwise the reason says why not.
    #[serde(rename_all = "camelCase")]
    UpdateAvailable {
        version: String,
        no_download_reason: Option<NoDownloadReason>,
    },
    #[serde(rename_all = "camelCase")]
    UpdateNotAvailable {
        checked_at: Millis,
    },
    #[serde(rename_all = "camelCase")]
    Error {
        checked_at: Millis,
    },
}

/// The latest release, `GET /repos/Dumspy/wraex/releases/latest`. The transport
/// adds the User-Agent GitHub requires.
pub fn latest_release_request() -> HttpRequest {
    HttpRequest {
        method: Method::Get,
        url: format!("https://{UPDATE_HOST}/repos/Dumspy/wraex/releases/latest"),
        headers: vec![("accept", "application/vnd.github+json".to_owned())],
        body: None,
    }
}

/// Why Wraex cannot start the update itself, if it cannot.
///
/// `installed` is whether the app runs under the launcher, whose root holds the `app-<version>`
/// folders (`layout::root_of_app_exe`). A portable copy, a Linux or macOS build and a dev build
/// have no launcher to hand over to, which upstream reports before the flag, so `--no-updates`
/// only matters to an installed app. Otherwise the answer is `None`: the launcher downloads and
/// installs the update when the app restarts.
pub fn no_download_reason(args: &[String], installed: bool) -> Option<NoDownloadReason> {
    if !installed {
        Some(NoDownloadReason::NotSupported)
    } else if args.iter().any(|arg| arg == "--no-updates") {
        Some(NoDownloadReason::DisabledByFlag)
    } else {
        None
    }
}

/// `MAJOR.MINOR.PATCH`, then an optional `-prerelease`.
struct Version<'a> {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<&'a str>,
}

impl<'a> Version<'a> {
    fn parse(text: &'a str) -> Option<Self> {
        let (core, prerelease) = match text.split_once('-') {
            Some((core, pre)) if !pre.is_empty() => (core, Some(pre)),
            Some(_) => return None,
            None => (text, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self { major, minor, patch, prerelease })
    }
}

/// Compares two `MAJOR.MINOR.PATCH[-prerelease]` versions.
///
/// A prerelease sorts below the version it belongs to, and two prereleases compare as plain
/// strings; `None` when either side cannot be read. The launcher walks `app-<version>`
/// folders with it, so one rule decides both "is there an update" and "which folder is
/// newer".
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let a = Version::parse(a)?;
    let b = Version::parse(b)?;
    Some(match (a.major, a.minor, a.patch).cmp(&(b.major, b.minor, b.patch)) {
        Ordering::Greater => Ordering::Greater,
        Ordering::Less => Ordering::Less,
        Ordering::Equal => match (a.prerelease, b.prerelease) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(b),
        },
    })
}

/// Whether `latest` is a newer version than `current`. A prerelease sorts below
/// the version it belongs to; prereleases compare as plain strings.
fn is_newer(latest: &str, current: &str) -> Option<bool> {
    compare_versions(latest, current).map(|order| order == Ordering::Greater)
}

/// [`UpdateInfo`] for a published `version` against the running `current`. A version
/// neither side can read is an error, like a failed request. [`parse_latest_release`]
/// and [`check_source`] share it, so both decide "newer" the same way.
fn assess(version: &str, current: &str, no_download_reason: Option<NoDownloadReason>, now: Millis) -> UpdateInfo {
    match is_newer(version, current) {
        Some(true) => UpdateInfo::UpdateAvailable { version: version.to_owned(), no_download_reason },
        Some(false) => UpdateInfo::UpdateNotAvailable { checked_at: now },
        None => UpdateInfo::Error { checked_at: now },
    }
}

/// Turns a `/releases/latest` response into [`UpdateInfo`]. `current` is the
/// running version; a missing release (404) means there is nothing to offer.
pub fn parse_latest_release(
    status: u16,
    body: &str,
    current: &str,
    no_download_reason: Option<NoDownloadReason>,
    now: Millis,
) -> UpdateInfo {
    // The notify-only check reads the tag alone: an asset list it cannot parse must not
    // turn a newer release into an error here. [`source::GitHubReleases`] reads the rest.
    #[derive(Deserialize)]
    struct LatestTag {
        tag_name: String,
    }

    match status {
        200 => match serde_json::from_str::<LatestTag>(body) {
            Ok(release) => assess(source::version_from_tag(&release.tag_name), current, no_download_reason, now),
            Err(_) => UpdateInfo::Error { checked_at: now },
        },
        404 => UpdateInfo::UpdateNotAvailable { checked_at: now },
        _ => UpdateInfo::Error { checked_at: now },
    }
}

/// Checks the latest release once. A failed request is an [`UpdateInfo::Error`]
/// like a bad answer.
pub fn check(transport: &impl Transport, now: Millis, no_download_reason: Option<NoDownloadReason>) -> UpdateInfo {
    match transport.send(&latest_release_request()) {
        Ok(response) => {
            parse_latest_release(response.status, &response.body, env!("CARGO_PKG_VERSION"), no_download_reason, now)
        }
        Err(_) => UpdateInfo::Error { checked_at: now },
    }
}

/// Checks through a [`ReleaseSource`] instead of a bare [`Transport`].
///
/// Hands the [`Release`] back when it is newer, so the launcher can download its zip
/// ([`download::download_zip`]). A source that cannot answer is an [`UpdateInfo::Error`], like
/// a failed request; a version semver cannot read is one too, and no release is offered then.
pub fn check_source(
    source: &impl ReleaseSource,
    current: &str,
    no_download_reason: Option<NoDownloadReason>,
    now: Millis,
) -> (UpdateInfo, Option<Release>) {
    match source.latest() {
        Ok(Some(release)) => {
            let info = assess(&release.version, current, no_download_reason, now);
            let offer = matches!(&info, UpdateInfo::UpdateAvailable { .. }).then_some(release);
            (info, offer)
        }
        Ok(None) => (UpdateInfo::UpdateNotAvailable { checked_at: now }, None),
        Err(_) => (UpdateInfo::Error { checked_at: now }, None),
    }
}

#[cfg(test)]
#[expect(clippy::disallowed_macros, reason = "expected JSON written as literals")]
mod tests {
    use std::cell::RefCell;

    use serde_json::json;

    use super::*;
    use crate::trade::api::HttpResponse;

    fn release(tag: &str) -> String {
        json!({ "tag_name": tag, "name": tag }).to_string()
    }

    fn parsed(status: u16, body: &str, current: &str) -> UpdateInfo {
        parse_latest_release(status, body, current, Some(NoDownloadReason::NotSupported), 42)
    }

    #[test]
    fn newer_tags_are_available() {
        assert_eq!(
            parsed(200, &release("v0.2.0"), "0.1.0"),
            UpdateInfo::UpdateAvailable {
                version: "0.2.0".into(),
                no_download_reason: Some(NoDownloadReason::NotSupported)
            }
        );
        // Compared as numbers, not strings.
        assert_eq!(
            parsed(200, &release("v0.10.0"), "0.9.0"),
            UpdateInfo::UpdateAvailable {
                version: "0.10.0".into(),
                no_download_reason: Some(NoDownloadReason::NotSupported)
            }
        );
        assert!(matches!(parsed(200, &release("1.0.0"), "0.9.9"), UpdateInfo::UpdateAvailable { .. }));
    }

    #[test]
    fn equal_and_older_tags_are_not_available() {
        assert_eq!(parsed(200, &release("v0.1.0"), "0.1.0"), UpdateInfo::UpdateNotAvailable { checked_at: 42 });
        assert_eq!(parsed(200, &release("v0.1.0"), "0.2.0"), UpdateInfo::UpdateNotAvailable { checked_at: 42 });
    }

    #[test]
    fn a_prerelease_sorts_below_its_version() {
        assert_eq!(parsed(200, &release("v0.2.0-rc.1"), "0.2.0"), UpdateInfo::UpdateNotAvailable { checked_at: 42 });
        assert_eq!(
            parsed(200, &release("v0.2.0"), "0.2.0-rc.1"),
            UpdateInfo::UpdateAvailable {
                version: "0.2.0".into(),
                no_download_reason: Some(NoDownloadReason::NotSupported)
            }
        );
        assert!(matches!(parsed(200, &release("v0.2.0-rc.2"), "0.2.0-rc.1"), UpdateInfo::UpdateAvailable { .. }));
    }

    #[test]
    fn versions_compare_numerically_with_prereleases_below_their_release() {
        assert_eq!(compare_versions("0.2.0", "0.10.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("0.10.0", "0.2.0"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.2.0", "0.2.0"), Some(Ordering::Equal));
        assert_eq!(compare_versions("0.2.0-rc.1", "0.2.0"), Some(Ordering::Less));
        assert_eq!(compare_versions("0.2.0", "0.2.0-rc.1"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.2.0-rc.2", "0.2.0-rc.1"), Some(Ordering::Greater));
        assert_eq!(compare_versions("0.2.0-rc.1", "0.2.0-rc.1"), Some(Ordering::Equal));
        // A version a folder name could never be read back as.
        assert_eq!(compare_versions("nightly", "0.2.0"), None);
        assert_eq!(compare_versions("0.2", "0.2.0"), None);
        assert_eq!(compare_versions("0.2.0.1", "0.2.0"), None);
    }

    #[test]
    fn missing_releases_and_bad_answers() {
        assert_eq!(parsed(404, "{}", "0.1.0"), UpdateInfo::UpdateNotAvailable { checked_at: 42 });
        assert_eq!(parsed(500, "oops", "0.1.0"), UpdateInfo::Error { checked_at: 42 });
        assert_eq!(parsed(200, "not json", "0.1.0"), UpdateInfo::Error { checked_at: 42 });
        assert_eq!(parsed(200, "{}", "0.1.0"), UpdateInfo::Error { checked_at: 42 });
        // Tags semver cannot read.
        assert_eq!(parsed(200, &release("nightly"), "0.1.0"), UpdateInfo::Error { checked_at: 42 });
        assert_eq!(parsed(200, &release("v0.2"), "0.1.0"), UpdateInfo::Error { checked_at: 42 });
    }

    #[test]
    fn update_infos_serialise_like_the_reference() {
        assert_eq!(serde_json::to_value(UpdateInfo::Initial).unwrap(), json!({ "state": "initial" }));
        assert_eq!(
            serde_json::to_value(UpdateInfo::CheckingForUpdate).unwrap(),
            json!({ "state": "checking-for-update" })
        );
        assert_eq!(
            serde_json::to_value(UpdateInfo::UpdateAvailable {
                version: "0.2.0".into(),
                no_download_reason: Some(NoDownloadReason::DisabledByFlag),
            })
            .unwrap(),
            json!({ "state": "update-available", "version": "0.2.0", "noDownloadReason": "disabled-by-flag" })
        );
        assert_eq!(
            serde_json::to_value(UpdateInfo::UpdateNotAvailable { checked_at: 1_700_000_000_000 }).unwrap(),
            json!({ "state": "update-not-available", "checkedAt": 1_700_000_000_000u64 })
        );
    }

    /// Answers every request with the configured status and body.
    struct FakeGitHub {
        status: u16,
        body: String,
        sent: RefCell<Vec<HttpRequest>>,
    }

    impl Transport for FakeGitHub {
        fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
            self.sent.borrow_mut().push(request.clone());
            Ok(HttpResponse { status: self.status, body: self.body.clone(), ..Default::default() })
        }
    }

    fn github(status: u16, body: String) -> FakeGitHub {
        FakeGitHub { status, body, sent: RefCell::new(Vec::new()) }
    }

    #[test]
    fn check_asks_github_for_the_latest_release() {
        // `check` compares with the crate's own version, so the release is one no bump reaches.
        let github = github(200, release("v999.0.0"));
        let info = check(&github, 42, Some(NoDownloadReason::NotSupported));
        assert_eq!(
            info,
            UpdateInfo::UpdateAvailable {
                version: "999.0.0".into(),
                no_download_reason: Some(NoDownloadReason::NotSupported)
            }
        );
        let sent = &github.sent.borrow()[0];
        assert_eq!(sent.url, "https://api.github.com/repos/Dumspy/wraex/releases/latest");
        assert_eq!(sent.method, Method::Get);
        assert_eq!(sent.headers, [("accept", "application/vnd.github+json".to_owned())]);
        assert_eq!(sent.body, None);
    }

    #[test]
    fn a_failed_request_is_an_error() {
        struct Offline;
        impl Transport for Offline {
            fn send(&self, _: &HttpRequest) -> Result<HttpResponse, String> {
                Err("offline".into())
            }
        }

        assert_eq!(check(&Offline, 42, None), UpdateInfo::Error { checked_at: 42 });
    }

    #[test]
    fn no_download_reason_follows_the_install_and_the_flag() {
        let args = |args: &[&str]| args.iter().map(std::string::ToString::to_string).collect::<Vec<_>>();
        // Without a launcher (a portable copy, Linux, macOS) nothing can install an update.
        assert_eq!(no_download_reason(&args(&[]), false), Some(NoDownloadReason::NotSupported));
        assert_eq!(no_download_reason(&args(&["wraex", "--no-updates"]), false), Some(NoDownloadReason::NotSupported));
        // Under the launcher the restart installs it, unless the flag turns the check off.
        assert_eq!(no_download_reason(&args(&["wraex"]), true), None);
        assert_eq!(no_download_reason(&args(&["wraex", "--no-updates"]), true), Some(NoDownloadReason::DisabledByFlag));
    }

    /// A [`ReleaseSource`] that answers with whatever the test configured.
    struct FakeSource(Result<Option<Release>, String>);

    impl ReleaseSource for FakeSource {
        fn latest(&self) -> Result<Option<Release>, String> {
            self.0.clone()
        }

        fn download(&self, _: &source::Asset, _: &mut dyn std::io::Write) -> Result<u64, String> {
            Err("a check never downloads".to_owned())
        }
    }

    fn checked(result: Result<Option<Release>, String>, current: &str) -> (UpdateInfo, Option<Release>) {
        check_source(&FakeSource(result), current, Some(NoDownloadReason::NotSupported), 42)
    }

    fn archive(name: &str) -> source::Asset {
        source::Asset { name: name.into(), url: "https://github.com/x".into(), size: 1, sha256: None }
    }

    #[test]
    fn a_newer_release_is_offered_with_its_assets() {
        let release =
            Release { version: "0.2.0".into(), assets: vec![archive("wraex-0.2.0-x86_64-pc-windows-msvc.zip")] };
        let (info, offer) = checked(Ok(Some(release.clone())), "0.1.0");
        assert_eq!(
            info,
            UpdateInfo::UpdateAvailable {
                version: "0.2.0".into(),
                no_download_reason: Some(NoDownloadReason::NotSupported)
            }
        );
        assert_eq!(offer, Some(release), "the launcher's download needs the release's assets");
    }

    #[test]
    fn equal_older_and_missing_releases_offer_nothing() {
        let older = Release { version: "0.1.0".into(), assets: Vec::new() };
        let (info, offer) = checked(Ok(Some(older)), "0.1.0");
        assert_eq!(info, UpdateInfo::UpdateNotAvailable { checked_at: 42 });
        assert_eq!(offer, None);

        let (info, offer) = checked(Ok(None), "0.1.0");
        assert_eq!(info, UpdateInfo::UpdateNotAvailable { checked_at: 42 });
        assert_eq!(offer, None);
    }

    #[test]
    fn a_failed_source_or_an_unreadable_version_is_an_error() {
        let (info, offer) = checked(Err("offline".into()), "0.1.0");
        assert_eq!(info, UpdateInfo::Error { checked_at: 42 });
        assert_eq!(offer, None);

        let nightly = Release { version: "nightly".into(), assets: vec![archive("wraex-nightly.zip")] };
        let (info, offer) = checked(Ok(Some(nightly)), "0.1.0");
        assert_eq!(info, UpdateInfo::Error { checked_at: 42 });
        assert_eq!(offer, None, "nothing is offered for a version Wraex cannot compare");
    }
}
