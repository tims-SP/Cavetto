#[cfg(feature = "webdav")]
use crate::dav::Dav;
use crate::local::{self, Entry, Local, Progress};
use std::fs;
#[cfg(feature = "webdav")]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(feature = "webdav")]
use std::net::TcpListener;
#[cfg(unix)]
fn create_dir_symlink(original: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(original, link)
}

#[cfg(windows)]
fn create_dir_symlink(original: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_dir(original, link)
}

#[cfg(windows)]
fn symlink_privilege_unavailable(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(1314) || error.raw_os_error() == Some(5)
}

#[cfg(not(windows))]
fn symlink_privilege_unavailable(_error: &std::io::Error) -> bool {
    false
}
use std::path::Path;
use std::sync::atomic::Ordering;
#[cfg(feature = "webdav")]
use std::sync::Arc;
#[cfg(feature = "webdav")]
use std::time::Duration;
use tempfile::{tempdir, TempDir};

fn library() -> (TempDir, Local) {
    let dir = tempdir().unwrap();
    fs::create_dir(dir.path().join("library")).unwrap();
    let local = Local::open(&dir.path().join("library"), &dir.path().join("private")).unwrap();
    (dir, local)
}

fn here() -> &'static Path {
    Path::new("")
}

fn entry(local: &Local, path: &str) -> Entry {
    let path = Path::new(path);
    local
        .list(path.parent().unwrap(), "", &Progress::default())
        .unwrap()
        .entries
        .into_iter()
        .find(|item| item.path == path)
        .unwrap()
}

#[test]
fn local_management_round_trip_preserves_data_and_refuses_overwrite() {
    let (dir, local) = library();
    let progress = Progress::default();
    local.mkdir(here(), "Drafts").unwrap();
    local
        .save(
            Path::new("Drafts"),
            "A File.txt",
            "Chapter".as_bytes(),
            Some(7),
            &progress,
        )
        .unwrap();
    let result = local.list(here(), "file.TXT", &progress).unwrap();
    assert_eq!(result.entries.len(), 1);
    let doc = &result.entries[0];
    assert_eq!(local::preview(local.read(doc).unwrap()).unwrap(), "Chapter");
    assert_eq!(
        local.share(doc).unwrap().canonicalize().unwrap(),
        dir.path()
            .join("library/Drafts/A File.txt")
            .canonicalize()
            .unwrap()
    );
    assert!(local
        .save(
            Path::new("Drafts"),
            doc.name(),
            b"x".as_slice(),
            None,
            &progress
        )
        .is_err());
    let drafts = entry(&local, "Drafts");
    assert!(local.delete(&drafts).is_err());
    assert!(local
        .copy(&drafts, Path::new("Drafts"), "nested", &progress)
        .is_err());
    local.copy(&drafts, here(), "Backup", &progress).unwrap();
    let copy = entry(&local, "Backup/A File.txt");
    assert_eq!(
        local::preview(local.read(&copy).unwrap()).unwrap(),
        "Chapter"
    );
    assert!(local
        .relocate(doc, Path::new("Backup"), doc.name())
        .is_err());
    local.relocate(doc, here(), "Final.txt").unwrap();
    assert!(local.share(doc).is_err());
    let file = entry(&local, "Final.txt");
    local.copy(&file, here(), "Duplicate", &progress).unwrap();
    local.relocate(&file, here(), "Renamed").unwrap();
    local.delete(&entry(&local, "Renamed")).unwrap();
    local.delete(&entry(&local, "Drafts")).unwrap();
    assert_eq!(local.list(here(), "", &progress).unwrap().entries.len(), 2);
}

#[test]
fn untrusted_names_changed_selections_links_and_special_files_are_rejected() {
    let (dir, local) = library();
    let root = dir.path().join("library");
    let protected = dir.path().join("private/secret");
    fs::write(&protected, b"private").unwrap();
    let link_ok = match create_dir_symlink(&dir.path().join("private"), &root.join("link")) {
        Ok(()) => true,
        Err(error) if symlink_privilege_unavailable(&error) => false,
        Err(error) => panic!("failed to create directory symlink: {error}"),
    };
    fs::hard_link(&protected, root.join("hard")).unwrap();
    fs::write(root.join("visible"), b"first").unwrap();
    let progress = Progress::default();
    let listing = local.list(here(), "", &progress).unwrap();
    assert_eq!(listing.entries.len(), 1);
    assert_eq!(listing.skipped, if link_ok { 2 } else { 1 });
    for f in [
        "",
        ".",
        "..",
        "/etc",
        "sub/path",
        "..\\other",
        "\n",
        "a\0b",
        "\u{202e}exe.txt",
    ] {
        assert!(local.mkdir(here(), f).is_err(), "{f:?}");
    }
    for path in ["..", "link", "../private", "/", "/tmp"] {
        assert!(local.list(Path::new(path), "", &progress).is_err());
        assert!(local
            .save(
                Path::new(path),
                "outside",
                b"data".as_slice(),
                None,
                &progress
            )
            .is_err());
    }
    let old = &listing.entries[0];
    fs::rename(root.join("visible"), root.join("original")).unwrap();
    fs::write(root.join("visible"), b"other").unwrap();
    assert!(local.delete(old).is_err());
    assert!(local.relocate(old, here(), "X").is_err());
    assert!(local.share(old).is_err());
    assert_eq!(fs::read(root.join("visible")).unwrap(), b"other");
    assert_eq!(fs::read(protected).unwrap(), b"private");
}

#[test]
fn cancellation_and_truncation_do_not_publish_partial_data() {
    let (dir, local) = library();
    let root = dir.path().join("library");
    let p = Progress::default();
    assert!(local
        .save(here(), "truncated", b"part".as_slice(), Some(500), &p)
        .is_err());
    p.stop.store(true, Ordering::Relaxed);
    assert!(local
        .save(here(), "cancelled", b"part".as_slice(), None, &p)
        .is_err());
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
    assert!(local::preview(&[0, 2, 7][..]).unwrap().contains("00 02 07"));
    assert!(local::preview(vec![b'x'; 9000].as_slice())
        .unwrap()
        .contains("8 KiB"));
}

#[cfg(feature = "webdav")]
struct Exchange {
    request: &'static str,
    required_header: &'static str,
    input: &'static str,
    status: &'static str,
    extra: &'static str,
    output: &'static str,
}

#[cfg(feature = "webdav")]
fn server(exchanges: Vec<Exchange>) -> (Dav, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let dav = Dav::new(
        &format!("http://{}/dav", listener.local_addr().unwrap()),
        None,
    )
    .unwrap();
    let thread = std::thread::spawn(move || {
        for expected in exchanges {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim_end(), format!("{} HTTP/1.1", expected.request));
            let mut length = 0;
            let mut matched = false;
            let mut headers = std::collections::BTreeMap::new();
            loop {
                line.clear();
                assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((header, value)) = line.split_once(':') {
                    if header.eq_ignore_ascii_case("Content-Length") {
                        length = value.trim().parse().unwrap();
                    }
                    assert!(!header.eq_ignore_ascii_case("authorization"));
                    headers.insert(header.to_ascii_lowercase(), value.trim().to_owned());
                }
                matched |= line
                    .trim_end()
                    .eq_ignore_ascii_case(expected.required_header);
            }
            assert!(matched, "Missing {}", expected.required_header);
            if expected.request.starts_with("MOVE ") || expected.request.starts_with("COPY ") {
                assert_eq!(headers["if-match"], r#""v1""#);
                assert_eq!(headers["overwrite"], "F");
                assert_eq!(
                    headers["destination"],
                    format!(
                        "http://{}/dav/New%20folder/A%20Copy.txt",
                        listener.local_addr().unwrap()
                    )
                );
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            assert!(String::from_utf8(body).unwrap().contains(expected.input));
            write!(
                socket,
                "HTTP/1.1 {}\r\nConnection: close\r\n{}Content-Length: {}\r\n\r\n{}",
                expected.status,
                expected.extra,
                expected.output.len(),
                expected.output
            )
            .unwrap();
        }
    });
    (dav, thread)
}

#[cfg(feature = "webdav")]
const LIST: &str = r#"<D:multistatus xmlns:D="DAV:">
<D:response><D:href>/dav/</D:href></D:response>
<D:response><D:href>/dav/folder/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response><D:href>/dav/Tea%20time.txt</D:href><D:propstat><D:prop><D:resourcetype/><D:getcontentlength>4</D:getcontentlength><D:getetag>"v1"</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
<D:response><D:href>/dav/..%2fother</D:href></D:response>
<D:response><D:href>https://unrelated.invalid/dav/other</D:href></D:response>
<D:response><D:href>/outside</D:href></D:response>
</D:multistatus>"#;

#[cfg(feature = "webdav")]
#[test]
fn webdav_depth_one_preview_conditional_download_and_upload_over_http() {
    let (_dir, local) = library();
    let (dav, server) = server(vec![
        Exchange {
            request: "PROPFIND /dav/",
            required_header: "Depth: 1",
            input: "getetag",
            status: "207 Multi-Status",
            extra: "",
            output: LIST,
        },
        Exchange {
            request: "GET /dav/Tea%20time.txt",
            required_header: "Range: bytes=0-8192",
            input: "",
            status: "206 Partial Content",
            extra: "",
            output: "note",
        },
        Exchange {
            request: "GET /dav/Tea%20time.txt",
            required_header: "If-Match: \"v1\"",
            input: "",
            status: "200 OK",
            extra: "",
            output: "note",
        },
        Exchange {
            request: "PUT /dav/folder/Tea%20time.txt",
            required_header: "If-None-Match: *",
            input: "note",
            status: "201 Created",
            extra: "",
            output: "",
        },
        Exchange {
            request: "PUT /dav/folder/Tea%20time.txt",
            required_header: "If-None-Match: *",
            input: "note",
            status: "412 Precondition Failed",
            extra: "",
            output: "",
        },
    ]);
    let p = Arc::new(Progress::default());
    let list = dav.list(here(), "", &p).unwrap();
    assert_eq!(list.entries.len(), 2);
    assert_eq!(list.skipped, 3);
    assert!(list.entries[0].folder);
    let item = &list.entries[1];
    assert_eq!(item.name(), "Tea time.txt");
    assert_eq!(dav.preview(item).unwrap(), "note");
    dav.download(item, &local, here(), &p).unwrap();
    let doc = entry(&local, item.name());
    assert_eq!(local::preview(local.read(&doc).unwrap()).unwrap(), "note");
    let folder = &list.entries[0].path;
    dav.upload(&local, &doc, folder, p.clone()).unwrap();
    assert!(dav
        .upload(&local, &doc, folder, p)
        .unwrap_err()
        .to_string()
        .contains("conflict"));
    server.join().unwrap();
}

#[cfg(feature = "webdav")]
#[test]
fn webdav_subtitle_is_read_once_in_memory_for_the_selected_revision() {
    let text = "WEBVTT\n\n00:00.000 --> 00:01.000\nCaption";
    let (dav, server) = server(vec![Exchange {
        request: "GET /dav/cue.vtt",
        required_header: "If-Match: \"v1\"",
        input: "",
        status: "200 OK",
        extra: "",
        output: text,
    }]);
    let dav = Arc::new(dav);
    let mut entry = Entry {
        path: "cue.vtt".into(),
        folder: false,
        size: Some(text.len() as u64),
        revision: local::Revision::Dav(Some("\"v1\"".into())),
    };
    let request = crate::SubtitleRequest::new(dav.clone(), entry.clone());
    let copy = request.clone();
    assert_eq!(request.read().unwrap(), text.as_bytes());
    assert!(copy.read().unwrap_err().contains("already used"));
    server.join().unwrap();
    entry.size = Some(512 * 1024 + 1);
    assert!(!crate::dav::can_send_subtitles(&entry));
    entry.size = None;
    entry.path = "cue.txt".into();
    assert!(!crate::dav::can_send_subtitles(&entry));
    entry.path = "cue.SRT".into();
    assert!(crate::dav::can_send_subtitles(&entry));
    entry.revision = local::Revision::Dav(None);
    assert!(!crate::dav::can_send_subtitles(&entry));
}

#[cfg(feature = "webdav")]
#[test]
fn webdav_rejects_embedded_secrets_cleartext_auth_and_redirects() {
    for url in [
        "file:///tmp",
        "http://example.org/dav/",
        "https://user:pass@example.org",
        "https://example.org?token=secret",
        "https://example.org/#ignored",
    ] {
        assert!(Dav::new(url, None).is_err());
    }
    assert!(Dav::new("http://127.0.0.1", Some(("u".into(), "p".into()))).is_err());
    let (dav, server) = server(vec![Exchange {
        request: "PROPFIND /dav/",
        required_header: "Depth: 1",
        input: "propfind",
        status: "302 Found",
        extra: "Location: https://unrelated.invalid/\r\n",
        output: "",
    }]);
    let failure = dav.list(here(), "", &Progress::default()).err().unwrap();
    assert!(failure.to_string().contains("Redirect"));
    server.join().unwrap();
}

#[test]
fn private_subtree_is_not_listed_or_released_via_folder_copy() {
    let dir = tempdir().unwrap();
    let state = dir.path().join("settings/private");
    let local = Local::open(dir.path(), &state).unwrap();
    fs::write(state.join("key"), b"sensitive").unwrap();
    let progress = Progress::default();
    let list = local.list(here(), "key", &progress).unwrap();
    assert!(list.entries.is_empty());
    assert_eq!(list.skipped, 1);
    let parent = entry(&local, "settings");
    assert!(local.copy(&parent, here(), "public", &progress).is_err());
    assert!(local.relocate(&parent, here(), "public").is_err());
    assert!(local
        .list(Path::new("settings/private"), "", &progress)
        .is_err());
}

#[test]
fn mixed_folder_copy_fails_without_exposing_a_partial_tree() {
    let (dir, local) = library();
    local.mkdir(here(), "source").unwrap();
    let source = dir.path().join("library/source");
    fs::write(source.join("regular"), b"example").unwrap();
    match create_dir_symlink(&dir.path().join("private"), &source.join("unsafe")) {
        Ok(()) => {}
        Err(error) if symlink_privilege_unavailable(&error) => return,
        Err(error) => panic!("failed to create directory symlink: {error}"),
    }
    let item = entry(&local, "source");
    assert!(local
        .copy(&item, here(), "new", &Progress::default())
        .is_err());
    assert_eq!(fs::read_dir(dir.path().join("library")).unwrap().count(), 1);
}

#[cfg(feature = "webdav")]
#[test]
fn webdav_authoring_is_conditional_and_never_recursive() {
    let (dav, server) = server(vec![
        Exchange {
            request: "OPTIONS /dav/",
            required_header: "Accept-Encoding: identity",
            input: "",
            status: "200 OK",
            extra: "Allow: GET, PUT, PROPFIND, MKCOL, COPY, MOVE, DELETE\r\n",
            output: "",
        },
        Exchange {
            request: "PROPFIND /dav/",
            required_header: "Depth: 1",
            input: "resourcetype",
            status: "207 Multi-Status",
            extra: "",
            output: LIST,
        },
        Exchange {
            request: "MKCOL /dav/New%20folder/",
            required_header: "If-None-Match: *",
            input: "",
            status: "201 Created",
            extra: "",
            output: "",
        },
        Exchange {
            request: "COPY /dav/Tea%20time.txt",
            required_header: "Overwrite: F",
            input: "",
            status: "201 Created",
            extra: "",
            output: "",
        },
        Exchange {
            request: "MOVE /dav/Tea%20time.txt",
            required_header: "If-Match: \"v1\"",
            input: "",
            status: "412 Precondition Failed",
            extra: "",
            output: "",
        },
        Exchange {
            request: "DELETE /dav/Tea%20time.txt",
            required_header: "If-Match: \"v1\"",
            input: "",
            status: "204 No Content",
            extra: "",
            output: "",
        },
    ]);
    let methods = dav.methods(here()).unwrap();
    assert!(methods.mkdir && methods.copy && methods.relocate && methods.delete);
    let list = dav.list(here(), "", &Progress::default()).unwrap();
    let item = &list.entries[1];
    let mut folder = list.entries[0].clone();
    folder.revision = item.revision.clone();
    assert!(dav.delete(&folder).is_err());
    let mut unversioned = item.clone();
    unversioned.revision = local::Revision::Dav(None);
    assert!(dav.delete(&unversioned).is_err());
    assert!(dav
        .copy_or_move(&unversioned, here(), "changed", true)
        .is_err());
    assert!(dav
        .copy_or_move(item, Path::new(".."), "escaped", true)
        .is_err());
    assert!(dav.mkdir(here(), "../escape").is_err());
    dav.mkdir(here(), "New folder").unwrap();
    dav.copy_or_move(item, Path::new("New folder"), "A Copy.txt", false)
        .unwrap();
    assert!(dav
        .copy_or_move(item, Path::new("New folder"), "A Copy.txt", true)
        .unwrap_err()
        .to_string()
        .contains("conflict"));
    dav.delete(item).unwrap();
    server.join().unwrap();
}
