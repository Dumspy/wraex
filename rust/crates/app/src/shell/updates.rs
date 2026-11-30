//! The update worker: the check and the answer the app shows.
//!
//! Upstream's `AppUpdater.ts` asks electron-updater at launch and every
//! [`CHECK_INTERVAL_MS`]; electron-updater also downloads and installs. Wraex keeps only the
//! check here: the launcher at the install root downloads, verifies and unpacks a newer
//! release (Dumspy/wraex#110), and [`updates::check_source`](wraex_core::updates::check_source)
//! answers whether one exists. An [`UpdateInfo::UpdateAvailable`] with no
//! [`NoDownloadReason`] is the app's cue to offer "Restart to update"; any other answer only
//! tells the About page what the check found.
//!
//! The worker runs one [`cycle`], then waits on a channel: [`CHECK_INTERVAL_MS`] passes, or
//! [`Updates::check_now`] wakes it for the About page's button. Nothing polls, and an idle app
//! wakes only when the interval ends or a check is asked for. The process ending stops it.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use wraex_core::updates::source::{GitHubReleases, ReleaseSource};
use wraex_core::updates::{self, NoDownloadReason, UpdateInfo};

/// How often upstream checks (`setInterval`, 16 hours).
pub use wraex_core::updates::CHECK_INTERVAL_MS;

/// The latest answer, shared with the app: the worker writes it, a settings window that opens
/// later reads it.
#[derive(Debug, Clone, Default)]
pub struct Updates {
    latest: Arc<Mutex<Option<UpdateInfo>>>,
    /// Wakes the worker for [`Updates::check_now`]; `None` on a shell that never spawned one.
    wake: Option<Arc<mpsc::Sender<()>>>,
}

impl Updates {
    /// The newest answer, if the worker has one the app has not applied yet.
    pub fn take(&self) -> Option<UpdateInfo> {
        self.latest.lock().ok().and_then(|mut latest| latest.take())
    }

    /// The answer as it stands, without consuming it.
    pub fn latest(&self) -> Option<UpdateInfo> {
        self.latest.lock().ok().and_then(|latest| latest.clone())
    }

    /// The About page's "Check now": wake the sleeping worker, which checks straight away.
    pub fn check_now(&self) {
        if let Some(wake) = &self.wake {
            _ = wake.send(());
        }
    }

    /// Start the worker: one cycle now, then one per [`CHECK_INTERVAL_MS`] or whenever
    /// [`Updates::check_now`] asks. `on_landed` runs on the worker thread with every state the
    /// page shows; the app's is an `AppHandle::update`, so its copies change on the UI thread.
    /// `no_download` is why a found update cannot be restarted into, or `None` when it can.
    pub fn spawn(
        on_landed: impl Fn(UpdateInfo) + Send + Sync + 'static,
        no_download: Option<NoDownloadReason>,
    ) -> Self {
        let (wake, requests) = mpsc::channel();
        let updates = Self { wake: Some(Arc::new(wake)), ..Self::default() };
        let worker = updates.clone();
        let started = std::thread::Builder::new().name("wraex-updates".to_owned()).spawn(move || {
            let transport = wraex_platform::http::HttpTransport::default();
            let source = GitHubReleases::new(&transport);
            loop {
                let request = Request { current: env!("CARGO_PKG_VERSION"), no_download, now: now() };
                cycle(&source, &request, &mut |info| {
                    if let Ok(mut latest) = worker.latest.lock() {
                        *latest = Some(info.clone());
                    }
                    on_landed(info);
                });
                match requests.recv_timeout(Duration::from_millis(CHECK_INTERVAL_MS)) {
                    // The interval passed or the About page asked: check again.
                    Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                    // The `Updates` is gone: nothing can read another answer.
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        if let Err(error) = started {
            // Without the worker the app simply never asks: a failed thread is not worth
            // failing the start over.
            wraex_platform::log!("wraex: the update worker could not start: {error}");
        }
        updates
    }
}

/// One [`cycle`]'s inputs besides the source: the version to compare against, whether the
/// launcher can install an update, and the wall clock.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub current: &'a str,
    pub no_download: Option<NoDownloadReason>,
    pub now: u64,
}

/// One worker cycle: check the latest release and publish the answer.
///
/// Nothing is downloaded here: the launcher owns that, so a failed download can never turn a
/// newer release into an [`UpdateInfo::Error`] the About page shows.
pub fn cycle(source: &impl ReleaseSource, request: &Request<'_>, publish: &mut dyn FnMut(UpdateInfo)) {
    let (info, _release) = updates::check_source(source, request.current, request.no_download, request.now);
    publish(info);
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use wraex_core::trade::api::{HttpRequest, HttpResponse};
    use wraex_core::updates::source::{Asset, Release};

    #[test]
    fn a_landed_answer_is_shared_once() {
        let status = 200;
        let body = r#"{"tag_name":"v0.0.1"}"#;
        let info =
            updates::check(&Fixed(HttpResponse { status, body: body.to_owned(), ..Default::default() }), 7, None);
        // `0.0.1` is older than this crate's version, so nothing is offered.
        assert!(matches!(info, UpdateInfo::UpdateNotAvailable { checked_at: 7 }));

        let updates = Updates::default();
        *updates.latest.lock().unwrap() = Some(info.clone());
        assert_eq!(updates.latest(), Some(info.clone()));
        assert_eq!(updates.take(), Some(info));
        assert_eq!(updates.take(), None);
    }

    /// "Check now" wakes the worker through its channel instead of waiting out the interval.
    #[test]
    fn check_now_wakes_the_worker() {
        let (wake, requests) = mpsc::channel();
        let updates = Updates { wake: Some(Arc::new(wake)), ..Updates::default() };
        updates.check_now();
        assert_eq!(requests.try_recv(), Ok(()));
    }

    struct Fixed(HttpResponse);

    impl wraex_core::trade::api::Transport for Fixed {
        fn send(&self, _: &HttpRequest) -> Result<HttpResponse, String> {
            Ok(self.0.clone())
        }
    }

    /// A release source answering from memory, with no network and no downloads: a check
    /// never fetches anything.
    struct FakeSource(Result<Option<Release>, String>);

    impl ReleaseSource for FakeSource {
        fn latest(&self) -> Result<Option<Release>, String> {
            self.0.clone()
        }

        fn download(&self, _: &Asset, _: &mut dyn Write) -> Result<u64, String> {
            Err("a check never downloads".to_owned())
        }
    }

    fn release(version: &str) -> Release {
        Release {
            version: version.to_owned(),
            assets: vec![Asset {
                name: format!("wraex-{version}-x86_64-pc-windows-msvc.zip"),
                url: "https://github.com/Dumspy/wraex/releases/download/v0.2.0/wraex.zip".into(),
                size: 1,
                sha256: None,
            }],
        }
    }

    /// Runs one cycle and collects what it published.
    fn run(source: &FakeSource, no_download: Option<NoDownloadReason>) -> Vec<UpdateInfo> {
        let mut published = Vec::new();
        let request = Request { current: "0.1.0", no_download, now: 42 };
        cycle(source, &request, &mut |info| published.push(info));
        published
    }

    #[test]
    fn a_newer_release_is_published_as_restartable() {
        let source = FakeSource(Ok(Some(release("0.2.0"))));

        let published = run(&source, None);

        assert_eq!(published, [UpdateInfo::UpdateAvailable { version: "0.2.0".into(), no_download_reason: None }]);
    }

    #[test]
    fn a_not_supported_platform_only_reports_the_update() {
        let source = FakeSource(Ok(Some(release("0.2.0"))));

        let published = run(&source, Some(NoDownloadReason::NotSupported));

        assert_eq!(
            published,
            [UpdateInfo::UpdateAvailable {
                version: "0.2.0".into(),
                no_download_reason: Some(NoDownloadReason::NotSupported),
            }]
        );
    }

    #[test]
    fn a_release_that_is_not_newer_is_not_offered() {
        let source = FakeSource(Ok(Some(release("0.1.0"))));

        assert_eq!(run(&source, None), [UpdateInfo::UpdateNotAvailable { checked_at: 42 }]);
    }

    #[test]
    fn a_failed_check_is_an_error() {
        let source = FakeSource(Err("offline".to_owned()));

        assert_eq!(run(&source, None), [UpdateInfo::Error { checked_at: 42 }]);
    }
}
