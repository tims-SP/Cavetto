//! WebDAV is a separate, deliberately narrower provider. The endpoint and
//! credentials are local configuration, never supplied by a document or href.
use super::local::{self, Entry, Listing, Progress, Revision};
use percent_encoding::percent_decode_str;
use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    redirect::Policy,
    Method,
};
use roxmltree::{Document, Node, ParsingOptions};
use std::io::{Error, Read, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;
use url::Url;

const SUBTITLE_LIMIT: u64 = 512 * 1024;
const XML_LIMIT: u64 = 4 * 1024 * 1024;
const PROPS: &str = r#"<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/><D:getcontentlength/><D:getetag/></D:prop></D:propfind>"#;

#[derive(Default, Clone, Copy)]
pub struct Methods {
    pub mkdir: bool,
    pub copy: bool,
    pub relocate: bool,
    pub delete: bool,
}

impl Methods {
    pub fn report(self) -> String {
        let mut allowed = vec![];
        if self.mkdir {
            allowed.push("new folder");
        }
        if self.copy {
            allowed.push("copy");
        }
        if self.relocate {
            allowed.push("move and rename");
        }
        if self.delete {
            allowed.push("delete file");
        }
        if allowed.is_empty() {
            "No additional authoring methods advertised.".into()
        } else {
            format!(
                "Server advertises {}. Editing files requires a strong ETag.",
                allowed.join(", ")
            )
        }
    }
}

pub struct Dav {
    base: Url,
    auth: Option<(String, String)>,
}

pub fn can_send_subtitles(entry: &Entry) -> bool {
    !entry.folder
        && matches!(entry.revision, Revision::Dav(Some(_)))
        && entry.size.is_none_or(|n| n <= SUBTITLE_LIMIT)
        && entry
            .path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("srt") || s.eq_ignore_ascii_case("vtt"))
}

fn valid_url(url: &Url) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && url.host().is_some()
        && url.query().is_none()
        && url.fragment().is_none()
}

fn dav_error(e: reqwest::Error) -> Error {
    Error::other(e.without_url())
}

fn request_ok(response: Response, success: &[u16]) -> Result<Response> {
    let code = response.status();
    if success.contains(&code.as_u16()) {
        return Ok(response);
    }
    Err(Error::other(match code.as_u16() {
        401 | 403 => "WebDAV denied access. Check account permissions.".to_string(),
        409 | 412 => "Remote conflict. Refresh and choose a new name.".to_string(),
        405 | 501 => "This server does not support that WebDAV operation.".to_string(),
        300..=399 => "Redirect refused. Configure the final collection URL.".to_string(),
        _ => format!("Unexpected WebDAV status {code}"),
    }))
}

impl Dav {
    pub fn configured() -> Result<Self> {
        let endpoint = std::env::var("CAVETTO_WEBDAV_URL").map_err(|_| {
            Error::other("Set CAVETTO_WEBDAV_URL to an HTTPS collection and restart.")
        })?;
        let auth = match (
            std::env::var_os("CAVETTO_WEBDAV_USER"),
            std::env::var_os("CAVETTO_WEBDAV_PASSWORD"),
        ) {
            (None, None) => None,
            (Some(user), Some(pass)) => Some((
                user.into_string()
                    .map_err(|_| Error::other("Invalid WebDAV user"))?,
                pass.into_string()
                    .map_err(|_| Error::other("Invalid WebDAV password"))?,
            )),
            _ => {
                return Err(Error::other(
                    "Set both CAVETTO_WEBDAV_USER and CAVETTO_WEBDAV_PASSWORD.",
                ))
            }
        };
        Self::new(&endpoint, auth)
    }

    pub fn new(endpoint: &str, auth: Option<(String, String)>) -> Result<Self> {
        let mut base = Url::parse(endpoint).map_err(|_| Error::other("Invalid WebDAV URL"))?;
        let loopback =
            base.host_str() == Some("127.0.0.1") && auth.is_none() && base.scheme() == "http";
        if (!loopback && base.scheme() != "https") || !valid_url(&base) {
            return Err(Error::other(
                "Use an HTTPS collection without credentials, query or fragment.",
            ));
        }
        if !base.path().ends_with('/') {
            base.path_segments_mut().unwrap().push("");
        }
        Ok(Self { base, auth })
    }

    pub fn label(&self) -> String {
        self.base.as_str().trim_end_matches('/').to_owned()
    }

    fn url(&self, path: &Path, folder: bool) -> Result<Url> {
        let mut url = self.base.clone();
        let mut segments = url.path_segments_mut().unwrap();
        segments.pop_if_empty().extend(local::parts(path)?);
        if folder {
            segments.push("");
        }
        drop(segments);
        Ok(url)
    }

    fn request(&self, method: Method, url: &Url) -> Result<RequestBuilder> {
        let client = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(dav_error)?;
        let mut request = client
            .request(method, url.clone())
            .header("Accept-Encoding", "identity");
        if let Some((user, pass)) = &self.auth {
            request = request.basic_auth(user, Some(pass));
        }
        Ok(request)
    }

    // Collection OPTIONS is a hint, never a substitute for authorization.
    // Transfers remain usable with servers that omit Allow entirely.
    pub fn methods(&self, folder: &Path) -> Result<Methods> {
        let response = self
            .request(Method::OPTIONS, &self.url(folder, true)?)?
            .timeout(Duration::from_secs(5))
            .send()
            .map_err(dav_error)?;
        let response = request_ok(response, &[200, 204])?;
        let mut methods = Methods::default();
        for header in response.headers().get_all("Allow") {
            for verb in header
                .to_str()
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
            {
                match verb {
                    "MKCOL" => methods.mkdir = true,
                    "COPY" => methods.copy = true,
                    "MOVE" => methods.relocate = true,
                    "DELETE" => methods.delete = true,
                    _ => {}
                }
            }
        }
        Ok(methods)
    }

    pub fn mkdir(&self, folder: &Path, leaf: &str) -> Result<()> {
        let target = self.url(&folder.join(local::name(leaf)?), true)?;
        let request = self
            .request(Method::from_bytes(b"MKCOL").unwrap(), &target)?
            .header("If-None-Match", "*");
        change(request, &[201])
    }

    fn conditional(&self, method: Method, entry: &Entry) -> Result<RequestBuilder> {
        let Revision::Dav(Some(tag)) = &entry.revision else {
            return Err(Error::other("A strong WebDAV ETag is required"));
        };
        if entry.folder || entry.path.as_os_str().is_empty() {
            return Err(Error::other("Remote folders are protected"));
        }
        Ok(self
            .request(method, &self.url(&entry.path, false)?)?
            .header("If-Match", tag))
    }

    pub fn copy_or_move(
        &self,
        item: &Entry,
        destination: &Path,
        leaf: &str,
        moving: bool,
    ) -> Result<()> {
        let target = destination.join(local::name(leaf)?);
        if target == item.path {
            return Err(Error::other("Choose a different destination"));
        }
        let verb = if moving { "MOVE" } else { "COPY" };
        let request = self
            .conditional(Method::from_bytes(verb.as_bytes()).unwrap(), item)?
            .header("Destination", self.url(&target, false)?.as_str())
            .header("Overwrite", "F");
        change(request, &[201])
    }

    pub fn delete(&self, item: &Entry) -> Result<()> {
        change(self.conditional(Method::DELETE, item)?, &[200, 204])
    }

    pub fn list(&self, folder: &Path, query: &str, progress: &Progress) -> Result<Listing> {
        let url = self.url(folder, true)?;
        progress.check()?;
        let response = self
            .request(Method::from_bytes(b"PROPFIND").unwrap(), &url)?
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(PROPS)
            .send()
            .map_err(dav_error)?;
        let mut xml = String::new();
        request_ok(response, &[207])?
            .take(XML_LIMIT + 1)
            .read_to_string(&mut xml)?;
        if xml.len() as u64 > XML_LIMIT {
            return Err(Error::other("WebDAV listing exceeds 4 MiB"));
        }
        progress.check()?;
        parse_listing(&xml, &url, folder, query)
    }

    fn get(&self, entry: &Entry, preview: bool) -> Result<Response> {
        if entry.folder {
            return Err(Error::other("Select a remote file"));
        }
        let mut request = self.request(Method::GET, &self.url(&entry.path, false)?)?;
        if let Revision::Dav(Some(tag)) = &entry.revision {
            request = request.header("If-Match", tag);
        }
        if preview {
            request = request.header("Range", format!("bytes=0-{}", local::PREVIEW));
        }
        let response = request.send().map_err(dav_error)?;
        request_ok(response, if preview { &[200, 206] } else { &[200] })
    }

    pub fn preview(&self, entry: &Entry) -> Result<String> {
        local::preview(self.get(entry, true)?)
    }

    pub fn subtitles(&self, entry: &Entry) -> Result<Vec<u8>> {
        if !can_send_subtitles(entry) {
            return Err(Error::other(
                "Select SRT or WebVTT with a strong ETag up to 512 KiB",
            ));
        }
        let response = self
            .conditional(Method::GET, entry)?
            .timeout(Duration::from_secs(20))
            .send()
            .map_err(dav_error)?;
        let mut bytes = vec![];
        request_ok(response, &[200])?
            .take(SUBTITLE_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > SUBTITLE_LIMIT
            || entry.size.is_some_and(|n| n != bytes.len() as u64)
        {
            return Err(Error::other("Subtitle size changed or exceeds 512 KiB"));
        }
        Ok(bytes)
    }
}

fn change(request: RequestBuilder, success: &[u16]) -> Result<()> {
    let unknown = || Error::other("Outcome unknown. Refresh WebDAV before retrying.");
    let response = request.send().map_err(|_| unknown())?;
    if (response.status().is_success() && !success.contains(&response.status().as_u16()))
        || response.status().is_server_error()
    {
        return Err(unknown());
    }
    request_ok(response, success)?;
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android", windows))]
mod transfer {
    use super::*;
    use crate::local::Local;
    use reqwest::blocking::Body;
    use std::sync::{atomic::Ordering, Arc};

    const LIMIT: u64 = 512 * 1024 * 1024;

    impl Dav {
        pub fn download(
            &self,
            entry: &Entry,
            local: &Local,
            target: &Path,
            progress: &Progress,
        ) -> Result<()> {
            progress.check()?;
            if entry.size.is_some_and(|n| n > LIMIT) {
                return Err(Error::other("Download exceeds 512 MiB"));
            }
            let response = self.get(entry, false)?;
            let size = entry.size.or_else(|| response.content_length());
            if size.is_some_and(|n| n > LIMIT) {
                return Err(Error::other("Download exceeds 512 MiB"));
            }
            local.save(
                target,
                entry.name(),
                Bounded {
                    inner: response,
                    remaining: LIMIT,
                },
                size,
                progress,
            )
        }

        pub fn upload(
            &self,
            local: &Local,
            entry: &Entry,
            folder: &Path,
            progress: Arc<Progress>,
        ) -> Result<()> {
            progress.check()?;
            let file = local.read(entry)?;
            let size = file.metadata()?.len();
            if size > LIMIT {
                return Err(Error::other("Upload exceeds 512 MiB"));
            }
            let target = self.url(&folder.join(local::name(entry.name())?), false)?;
            let body = Body::sized(
                Upload {
                    inner: file.take(size),
                    progress,
                },
                size,
            );
            let request = self
                .request(Method::PUT, &target)?
                .header("If-None-Match", "*")
                .body(body);
            change(request, &[201])
        }
    }

    struct Upload<R> {
        inner: R,
        progress: Arc<Progress>,
    }

    impl<R: Read> Read for Upload<R> {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
            self.progress.check()?;
            let count = self.inner.read(buf)?;
            self.progress
                .bytes
                .fetch_add(count as u64, Ordering::Relaxed);
            Ok(count)
        }
    }

    struct Bounded<R> {
        inner: R,
        remaining: u64,
    }

    impl<R: Read> Read for Bounded<R> {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
            let count = self.inner.read(buf)?;
            self.remaining = self
                .remaining
                .checked_sub(count as u64)
                .ok_or_else(|| Error::other("Download exceeds 512 MiB"))?;
            Ok(count)
        }
    }
}

fn child<'a, 'b>(node: Node<'a, 'b>, tag: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|n| n.has_tag_name(("DAV:", tag)))
}

// Resolve metadata only. Every actual request is rebuilt from the configured
// endpoint and one validated name per level, never the server's href.
fn direct_child(parent: &Url, raw: &str) -> Option<String> {
    let url = parent.join(raw).ok()?;
    if !valid_url(&url) || url.origin() != parent.origin() {
        return None;
    }
    let leaf = url.path().strip_prefix(parent.path())?;
    let leaf = leaf.strip_suffix('/').unwrap_or(leaf);
    let value = percent_decode_str(leaf).decode_utf8().ok()?;
    local::name(&value).ok().map(str::to_owned)
}

fn parse_listing(xml: &str, base: &Url, folder: &Path, query: &str) -> Result<Listing> {
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|_| Error::other("Invalid WebDAV XML response"))?;
    let root = doc.root_element();
    if !root.has_tag_name(("DAV:", "multistatus")) {
        return Err(Error::other("Not a WebDAV listing"));
    }
    let mut listing = Listing::default();
    let mut seen = std::collections::BTreeSet::new();
    let needle = query.trim().to_lowercase();
    for response in root
        .children()
        .filter(|n| n.has_tag_name(("DAV:", "response")))
    {
        let Some(href) = child(response, "href").and_then(|n| n.text()) else {
            continue;
        };
        if base.join(href).ok().as_ref().is_some_and(|url| {
            url.origin() == base.origin()
                && url.path().trim_end_matches('/') == base.path().trim_end_matches('/')
        }) {
            continue;
        }
        let Some(name) = direct_child(base, href) else {
            listing.skipped += 1;
            continue;
        };
        if !name.to_lowercase().contains(&needle) {
            continue;
        }
        let props = response
            .children()
            .filter(|n| n.has_tag_name(("DAV:", "propstat")))
            .filter(|n| {
                child(*n, "status")
                    .and_then(|s| s.text())
                    .and_then(|s| s.split_whitespace().nth(1))
                    == Some("200")
            })
            .find_map(|n| child(n, "prop"));
        let Some(props) = props else {
            listing.skipped += 1;
            continue;
        };
        if !seen.insert(name.clone()) {
            listing.skipped += 1;
            continue;
        }
        let resource_type = child(props, "resourcetype");
        let folder_entry =
            resource_type.and_then(|n| child(n, "collection")).is_some() || href.ends_with('/');
        let size = child(props, "getcontentlength")
            .and_then(|n| n.text())
            .and_then(|s| s.parse().ok());
        let tag = child(props, "getetag")
            .and_then(|n| n.text())
            .filter(|s| {
                resource_type.is_some()
                    && s.len() >= 2
                    && s.starts_with('"')
                    && s.ends_with('"')
                    && s.as_bytes()[1..s.len() - 1]
                        .iter()
                        .all(|b| matches!(*b, b'!' | b'#'..=b'~'))
            })
            .map(str::to_owned);
        listing.entries.push(Entry {
            path: PathBuf::from(folder).join(name),
            folder: folder_entry,
            size,
            revision: Revision::Dav(tag),
        });
    }
    listing.sort();
    Ok(listing)
}
