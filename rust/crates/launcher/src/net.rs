//! The launcher's own HTTP: the release check and the zip download.
//!
//! The app's transport (`wraex_platform::http`) does far more than a launcher needs — a cookie
//! jar, the trade hosts, gzip bodies — and depending on it would drag the tray and window code
//! into a small executable that has to start in milliseconds. This repeats only the part an
//! update needs: one GitHub API request with a short timeout, and a streamed asset download
//! that follows GitHub's one redirect, checking every hop's host first.
//!
//! The download sink counts the bytes so the progress bar moves, and fails when the user closed
//! the window, which stops the transfer between chunks (the same error path a dropped
//! connection takes).

use std::cell::RefCell;
use std::io::{self, Write};
use std::time::Duration;

use ureq::Agent;
use wraex_core::trade::api::{HttpRequest, HttpResponse, Method, Transport, USER_AGENT};
use wraex_core::updates::source::{Asset, Fetch, GitHubReleases, Release, ReleaseSource};
use wraex_core::updates::{MAX_DOWNLOAD_REDIRECTS, UPDATE_HOST, download_host_allowed};

/// The check's whole budget, connecting included: a start must never wait longer than this for
/// a network that is not there.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(4);

/// A release zip is tens of MB, which a slow line may take minutes for.
pub const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// A blocking HTTPS client for the update check and the release download.
///
/// `Debug` without the agent's guts: there is nothing in it a log line could use.
#[derive(Debug, Clone)]
pub struct Net {
    agent: Agent,
}

impl Default for Net {
    fn default() -> Self {
        Self::new()
    }
}

impl Net {
    /// Sends [`USER_AGENT`], never follows a redirect itself (the download checks each hop's
    /// host first) and reports a 404 as an answer rather than an error.
    pub fn new() -> Self {
        let config = Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .timeout_global(Some(CHECK_TIMEOUT))
            .build();
        Self { agent: config.into() }
    }
}

/// The host of an `https://` URL. Not a general URL parser: a release URL and its redirect are
/// both plain `https://host/path`, and anything else is refused.
fn host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    Some(rest.split(['/', '?']).next().unwrap_or(rest))
}

impl Transport for Net {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, String> {
        let host = host(&request.url).ok_or_else(|| format!("not an https URL: {}", request.url))?;
        if host != UPDATE_HOST {
            return Err(format!("host not allowed: {host}"));
        }
        let mut response = match request.method {
            Method::Get => {
                let mut get = self.agent.get(&request.url);
                for (name, value) in &request.headers {
                    get = get.header(*name, value.as_str());
                }
                get.call()
            }
            Method::Post => {
                let mut post = self.agent.post(&request.url);
                for (name, value) in &request.headers {
                    post = post.header(*name, value.as_str());
                }
                post.send(request.body.as_deref().unwrap_or(""))
            }
        }
        .map_err(|error| error.to_string())?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| Some((name.as_str().to_ascii_lowercase(), value.to_str().ok()?.to_owned())))
            .collect();
        let body = response.body_mut().read_to_string().map_err(|error| error.to_string())?;
        Ok(HttpResponse { status, headers, body })
    }
}

impl Fetch for Net {
    fn fetch(&self, url: &str, sink: &mut dyn Write) -> Result<u64, String> {
        let mut url = url.to_owned();
        let mut redirects = 0_usize;
        loop {
            let host = host(&url).ok_or_else(|| format!("not an https URL: {url}"))?;
            if !download_host_allowed(host, redirects > 0) {
                return Err(format!("host not allowed: {host}"));
            }
            let mut request = self.agent.get(&url).config().timeout_global(Some(DOWNLOAD_TIMEOUT)).build();
            request = request.header("accept", "application/octet-stream");
            let mut response = request.call().map_err(|error| error.to_string())?;
            let status = response.status();
            if status.is_redirection() {
                if redirects >= MAX_DOWNLOAD_REDIRECTS {
                    return Err(format!("too many redirects downloading {url}"));
                }
                let location = response
                    .headers()
                    .get(ureq::http::header::LOCATION)
                    .and_then(|value| value.to_str().ok())
                    .ok_or_else(|| format!("{status} from {url} without a Location"))?;
                url = redirect_target(&url, location)?;
                redirects = redirects.saturating_add(1);
                continue;
            }
            if !status.is_success() {
                return Err(format!("{status} from {url}"));
            }
            // `as_reader` streams; `read_to_vec` would stop at ureq's 10 MB body limit.
            let mut body = response.body_mut().as_reader();
            return io::copy(&mut body, sink).map_err(|error| error.to_string());
        }
    }
}

/// The absolute URL a redirect points at. GitHub sends `https://` asset URLs; a relative one is
/// refused instead of resolved, because resolving would need a URL parser this crate leaves out.
fn redirect_target(from: &str, location: &str) -> Result<String, String> {
    if location.starts_with("https://") {
        return Ok(location.to_owned());
    }
    Err(format!("the redirect from {from} is not an absolute https URL: {location}"))
}

/// A [`ReleaseSource`] that reports how many bytes it has streamed, and stops when the user
/// cancels.
///
/// `ReleaseSource::download` takes `&self`, while the report closure is `&mut`; the [`RefCell`]
/// is what lets the downloader hand the same closure one chunk at a time on the calling thread.
pub struct ProgressSource<'a> {
    releases: GitHubReleases<'a, Net>,
    report: RefCell<&'a mut dyn FnMut(u64, u64)>,
    cancelled: &'a dyn Fn() -> bool,
}

impl<'a> ProgressSource<'a> {
    /// Wraps `net` so every chunk written through it is reported through `report` (out of the
    /// asset's announced size) and every chunk checks `cancelled`.
    pub fn new(net: &'a Net, report: &'a mut dyn FnMut(u64, u64), cancelled: &'a dyn Fn() -> bool) -> Self {
        Self { releases: GitHubReleases::new(net), report: RefCell::new(report), cancelled }
    }
}

impl ReleaseSource for ProgressSource<'_> {
    fn latest(&self) -> Result<Option<Release>, String> {
        self.releases.latest()
    }

    fn download(&self, asset: &Asset, sink: &mut dyn Write) -> Result<u64, String> {
        let mut report = self.report.borrow_mut();
        let mut counting =
            CountingSink { sink, total: asset.size, written: 0, report: &mut **report, cancelled: self.cancelled };
        self.releases.download(asset, &mut counting)
    }
}

/// The sink that counts and reports. An error here is how a cancelled download reaches
/// `wraex_core::updates::download`, which deletes its `.part` file when the sink fails.
struct CountingSink<'a> {
    sink: &'a mut dyn Write,
    /// The size the release announced; 0 means "not announced", and the bar then stays empty.
    total: u64,
    written: u64,
    report: &'a mut dyn FnMut(u64, u64),
    cancelled: &'a dyn Fn() -> bool,
}

impl Write for CountingSink<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if (self.cancelled)() {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "the update was cancelled"));
        }
        let written = self.sink.write(buf)?;
        self.written = self.written.saturating_add(u64::try_from(written).unwrap_or_default());
        (self.report)(self.written, self.total);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.sink.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_is_the_origin_of_an_https_url() {
        assert_eq!(host("https://api.github.com/repos/Dumspy/wraex/releases/latest"), Some("api.github.com"));
        assert_eq!(host("https://github.com/x"), Some("github.com"));
        assert_eq!(host("https://github.com?x"), Some("github.com"));
        assert_eq!(host("http://api.github.com/x"), None, "plain http is never used");
        assert_eq!(host("/repos/x"), None);
    }

    #[test]
    fn only_the_update_host_is_asked_for_json() {
        let net = Net::new();
        let request = HttpRequest {
            method: Method::Get,
            url: "https://example.com/releases".to_owned(),
            headers: Vec::new(),
            body: None,
        };
        assert_eq!(net.send(&request).unwrap_err(), "host not allowed: example.com");
        let request = HttpRequest { url: "/relative".to_owned(), ..request };
        assert_eq!(net.send(&request).unwrap_err(), "not an https URL: /relative");
    }

    #[test]
    fn a_relative_redirect_is_refused_before_any_request() {
        assert_eq!(
            redirect_target("https://github.com/x", "https://release-assets.githubusercontent.com/y").unwrap(),
            "https://release-assets.githubusercontent.com/y"
        );
        let error = redirect_target("https://github.com/x", "/elsewhere").unwrap_err();
        assert!(error.contains("not an absolute https URL"), "{error}");
    }

    #[test]
    fn a_cancelled_sink_writes_nothing() {
        let mut sink = Vec::new();
        let cancelled = || true;
        let mut report = |_, _| {};
        let mut counting =
            CountingSink { sink: &mut sink, total: 10, written: 0, report: &mut report, cancelled: &cancelled };
        let error = counting.write(b"bytes").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(sink.is_empty(), "nothing reached the file after the window closed");
    }

    #[test]
    fn the_sink_reports_what_it_counted() {
        let mut sink = Vec::new();
        let cancelled = || false;
        let seen = RefCell::new(Vec::new());
        let mut report = |done: u64, total: u64| seen.borrow_mut().push((done, total));
        let mut counting =
            CountingSink { sink: &mut sink, total: 10, written: 0, report: &mut report, cancelled: &cancelled };
        counting.write_all(b"1234").unwrap();
        counting.write_all(b"567890").unwrap();
        assert_eq!(sink, b"1234567890");
        assert_eq!(seen.borrow().as_slice(), [(4, 10), (10, 10)]);
    }
}
