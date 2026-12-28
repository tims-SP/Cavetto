//! Real CLI processes using a loopback TCP listener, independently generated
//! publisher keys and isolated user profiles. No JavaScript or GUI is run.
use cavetto_core::{app, execution::SourceGeneration, Core};
use cavetto_install::sha256;
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use tempfile::tempdir;

const ID: &str = "org.example.notes";
const READ: &str = "read.token";
const PUBLISH: &str = "publish.token";
const PUBLIC: &str = "publisher.pub";

fn command(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cavetto-dev"));
    cmd.current_dir(root)
        .env_remove("CAVETTO_DEV_RUNTIME_TOKEN")
        .env_remove("CAVETTO_DEV_RUNTIME_ENDPOINT")
        .env("HTTP_PROXY", "http://127.0.0.1:1")
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env("NO_PROXY", "");
    cmd
}

fn data(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["ok"], true);
    value["data"].clone()
}

fn rejected(output: Output) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("cvreg1_"));
}

fn setup(root: &Path) {
    for name in [READ, PUBLISH] {
        let token = ["registry", "token", "--out", name];
        assert_eq!(
            data(command(root).args(token).output().unwrap()),
            json!({"created":true})
        );
        rejected(command(root).args(token).output().unwrap());
    }
    for (secret, public) in [("sign.pk8", PUBLIC), ("other.pk8", "other.pub")] {
        data(
            command(root)
                .args(["package", "keygen", "--secret", secret, "--public", public])
                .output()
                .unwrap(),
        );
    }
}

fn package(root: &Path, version: u64, label: &str, secret: &str) -> Vec<u8> {
    package_for(root, ID, version, label, secret)
}

fn package_for(root: &Path, id: &str, version: u64, label: &str, secret: &str) -> Vec<u8> {
    signed_for(root, id, version, label, secret, &["storage.app"])
}

fn signed(root: &Path, version: u64, label: &str, secret: &str, capabilities: &[&str]) -> Vec<u8> {
    signed_for(root, ID, version, label, secret, capabilities)
}

fn signed_for(
    root: &Path,
    id: &str,
    version: u64,
    label: &str,
    secret: &str,
    capabilities: &[&str],
) -> Vec<u8> {
    let source = format!("throw new Error('catalog must not evaluate {label}')");
    let digest = sha256(source.as_bytes());
    let manifest = json!({
        "artifact_id":id, "version":version, "name":"Notes", "capabilities":capabilities,
        "build_profile":"release", "artifact_format":"source_js", "framework":"solid",
        "artifact_digest":digest, "code_revision":format!("rev-{}", &digest[..12]),
        "sourcemap_file":null, "sourcemap_digest":null, "modules":[]
    });
    let dist = root.join("dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("app.js"), source).unwrap();
    fs::write(dist.join("app.js.manifest.json"), manifest.to_string()).unwrap();
    let output = root.join(label);
    app::pack(&dist, &root.join(secret), &output).unwrap();
    fs::read(output).unwrap()
}

fn serve(root: &Path, bind: &str, public: &str, read: &str) -> Child {
    serve_with(root, bind, public, read, &[])
}

fn serve_with(root: &Path, bind: &str, public: &str, read: &str, extra: &[&str]) -> Child {
    command(root)
        .args([
            "registry",
            "serve",
            "--root",
            "store",
            "--listen",
            bind,
            "--trust",
            &format!("{ID}={public}"),
            "--publish-token-file",
            PUBLISH,
            "--read-token-file",
            read,
            "--ready-file",
            "ready.json",
        ])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn wait_exit(child: &mut Child) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status.success();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("registry did not exit");
        }
        thread::sleep(Duration::from_millis(15));
    }
}

struct Server {
    root: PathBuf,
    url: String,
    child: Child,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn new(root: &Path) -> Self {
        Self::start(root, &[])
    }

    fn start(root: &Path, extra: &[&str]) -> Self {
        let mut server = Self {
            root: root.to_path_buf(),
            url: String::new(),
            child: serve_with(root, "127.0.0.1:0", PUBLIC, READ, extra),
        };
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            if let Ok(bytes) = fs::read(root.join("ready.json")) {
                let ready: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(ready.as_object().unwrap().len(), 2);
                let url = ready["url"].as_str().unwrap();
                assert!(url.starts_with("http://127.0.0.1:"));
                server.url = url.to_owned();
                return server;
            }
            if server.child.try_wait().unwrap().is_some() {
                let mut log = String::new();
                server
                    .child
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut log)
                    .unwrap();
                panic!("registry stopped before readiness: {log}");
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn call(&self, operation: &str, token: &str, args: &[&str]) -> Output {
        command(&self.root)
            .args([
                "registry",
                operation,
                "--url",
                &self.url,
                "--token-file",
                token,
            ])
            .args(args)
            .output()
            .unwrap()
    }

    fn install(&self, version: &str, public: &str) -> Output {
        self.call(
            "install",
            READ,
            &[
                "--id",
                ID,
                "--version",
                version,
                "--public",
                public,
                "--data-dir",
                "user",
            ],
        )
    }

    fn upload(&self, version: u64, body: Vec<u8>) -> u16 {
        let token = fs::read_to_string(self.root.join(PUBLISH)).unwrap();
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap()
            .post(format!("{}/v1/apps/{ID}/{version}", self.url))
            .bearer_auth(token.trim())
            .header("content-type", "application/octet-stream")
            .body(body)
            .send()
            .unwrap()
            .status()
            .as_u16()
    }

    fn stop(mut self) {
        #[cfg(unix)]
        {
            assert!(Command::new("kill")
                .args(["-INT", &self.child.id().to_string()])
                .status()
                .unwrap()
                .success());
            assert!(wait_exit(&mut self.child));
            assert!(!self.root.join("ready.json").exists());
        }
        #[cfg(not(unix))]
        {
            self.child.kill().unwrap();
            self.child.wait().unwrap();
            fs::remove_file(self.root.join("ready.json")).unwrap();
        }
    }
}

#[test]
fn trusted_publish_discover_download_install_and_recover_across_service_restart() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let first = package(root, 1, "v1.cavetto", "sign.pk8");
    let second = package(root, 2, "v2.cavetto", "sign.pk8");
    let server = Server::new(root);
    assert_eq!(
        data(server.call("list", READ, &[])),
        json!({"applications":[], "verified":false})
    );
    let args = ["--package", "v1.cavetto", "--public", PUBLIC];
    rejected(server.call("publish", READ, &args));
    rejected(server.call("list", PUBLISH, &[]));
    rejected(server.call("list", "sign.pk8", &[]));
    let info = data(server.call("publish", PUBLISH, &args));
    assert_eq!(info["digest"], sha256(&first));
    assert_eq!(data(server.call("publish", PUBLISH, &args)), info);
    let listing = data(server.call("list", READ, &[]));
    assert_eq!(listing["applications"], json!([info]));
    let download = [
        "--id",
        ID,
        "--version",
        "1",
        "--public",
        PUBLIC,
        "--out",
        "copy.cavetto",
    ];
    assert_eq!(data(server.call("download", READ, &download)), info);
    assert_eq!(fs::read(root.join("copy.cavetto")).unwrap(), first);
    rejected(server.call("download", READ, &download));
    rejected(server.install("1", "other.pub"));
    rejected(server.install("2", PUBLIC));
    let profile = root.join("user");
    assert!(!profile.exists());
    assert_eq!(data(server.install("1", PUBLIC)), info);
    {
        let mut core = Core::open_apps(&profile).unwrap();
        let launch = core.begin_trusted_app(ID).unwrap();
        assert_eq!(launch.info.version, 1);
        core.confirm_app(&launch).unwrap();
    }
    server.stop();
    let server = Server::new(root);
    assert_eq!(data(server.call("list", READ, &[])), listing);
    let receipt = data(server.call(
        "publish",
        PUBLISH,
        &["--package", "v2.cavetto", "--public", PUBLIC],
    ));
    assert_eq!(receipt["digest"], sha256(&second));
    assert_eq!(data(server.install("2", PUBLIC)), receipt);
    {
        let mut core = Core::open_apps(&profile).unwrap();
        let trial = core.begin_trusted_app(ID).unwrap();
        assert_eq!(trial.info.version, 2);
        // Process interruption before a successful host acknowledgement.
    }
    assert_eq!(
        Core::open_apps(&profile)
            .unwrap()
            .trusted_app_info(ID)
            .unwrap()
            .version,
        1
    );
    assert_eq!(data(server.install("2", PUBLIC)), receipt);
    let installation = {
        let mut core = Core::open_apps(&profile).unwrap();
        let trial = core.begin_trusted_app(ID).unwrap();
        core.confirm_app(&trial).unwrap();
        let (_owner, api) = SourceGeneration::prepare_installed(&trial).unwrap();
        api.invoke(
            "storage.app",
            "set",
            &json!({"key":"draft","value":"v2 draft"}),
        )
        .unwrap();
        trial.installation.clone()
    };
    let downgrade = server.install("1", PUBLIC);
    assert!(String::from_utf8_lossy(&downgrade.stderr).contains("version downgrade"));
    rejected(downgrade);
    let mut core = Core::open_apps(&profile).unwrap();
    let current = core.begin_trusted_app(ID).unwrap();
    assert_eq!(current.installation, installation);
    assert_eq!(current.info.version, 2);
    assert_eq!(current.info.digest, sha256(&second));
    assert!(!current.needs_confirmation);
    let (_owner, api) = SourceGeneration::prepare_installed(&current).unwrap();
    assert_eq!(
        api.invoke("storage.app", "get", &json!({"key":"draft"}))
            .unwrap()["value"],
        "v2 draft"
    );
    server.stop();
}

fn publish_error(output: Output, code: &str, status: u16, hint: &str) {
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.starts_with(&format!("cavetto-dev error: REGISTRY_PUBLISH_{code}: ")));
    assert!(error.contains(&format!("HTTP {status}")) && error.contains(hint));
    assert!(!error.contains("Check access and try again"));
    for private in ["private-", "127.0.0.1", "Bearer ", ".token", ".cavetto"] {
        assert!(!error.contains(private));
    }
    rejected(output);
}

#[cfg(unix)]
#[test]
fn publish_retry_after_directory_sync_failure_recovers_one_signed_object() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let original = package(root, 1, "original.cavetto", "sign.pk8");
    let changed = package(root, 1, "changed.cavetto", "sign.pk8");
    let server = Server::new(root);
    let objects = root.join("store/objects");
    let path = objects.join(format!("app-{ID}-v1.cavetto"));
    // Allow creation and rename, but deny opening the directory for sync_all.
    let permissions = fs::metadata(&objects).unwrap().permissions();
    fs::set_permissions(&objects, fs::Permissions::from_mode(0o300)).unwrap();
    if fs::File::open(&objects).is_ok() {
        fs::set_permissions(&objects, permissions).unwrap();
        eprintln!("directory permissions bypassed; run as an unprivileged user");
        return;
    }
    let first = server.upload(1, original.clone());
    let persisted = fs::read(&path);
    let metadata = fs::metadata(&path);
    let retry = server.upload(1, original.clone());
    fs::set_permissions(&objects, permissions).unwrap();
    assert_eq!((first, retry), (500, 500));
    assert_eq!(persisted.unwrap(), original);
    let inode = metadata.unwrap().ino();
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
    let list = |service: &Server| data(service.call("list", READ, &[]))["applications"].clone();
    assert_eq!(list(&server), json!([]));

    // A separate recipient has only a read credential and an independent
    // publisher pin. Even a complete file must not leak before reconciliation.
    let recipient = tempdir().unwrap();
    let reader = recipient.path();
    for name in [READ, PUBLIC] {
        fs::copy(root.join(name), reader.join(name)).unwrap();
    }
    let download = |service: &Server, out: &str| {
        command(reader)
            .args(["registry", "download", "--url", &service.url])
            .args(["--token-file", READ, "--id", ID, "--version", "1"])
            .args(["--public", PUBLIC, "--out", out])
            .output()
            .unwrap()
    };
    let recovered = "recovered.cavetto";
    rejected(download(&server, recovered));
    assert!(!reader.join(recovered).try_exists().unwrap());

    assert_eq!(server.upload(1, original.clone()), 200);
    let receipt = data(download(&server, recovered));
    assert_eq!(receipt["digest"], sha256(&original));
    assert_eq!(server.upload(1, changed), 409);
    let entries = list(&server);
    assert_eq!(entries.as_array().unwrap().len(), 1);
    assert_eq!(entries[0]["digest"], sha256(&original));
    server.stop();

    let reopened = Server::new(root);
    assert_eq!(list(&reopened), entries);
    assert_eq!(fs::read_dir(&objects).unwrap().count(), 1);
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
    assert_eq!(fs::read(&path).unwrap(), original);
    let restarted = "restarted.cavetto";
    assert_eq!(data(download(&reopened, restarted)), receipt);
    reopened.stop();

    // With the listener gone, verify both files from the recipient's disk.
    for name in [recovered, restarted] {
        let verified = command(reader)
            .args(["package", "verify", "--package", name, "--public", PUBLIC])
            .output()
            .unwrap();
        assert_eq!(data(verified), receipt);
        assert_eq!(fs::read(reader.join(name)).unwrap(), original);
    }
}

#[test]
fn publish_conflict_preserves_the_signed_release_across_restart() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let original = package(root, 1, "original.cavetto", "sign.pk8");
    package(root, 1, "changed.cavetto", "sign.pk8");
    let server = Server::new(root);
    let first = ["--package", "original.cavetto", "--public", PUBLIC];
    let changed = ["--package", "changed.cavetto", "--public", PUBLIC];
    let info = data(server.call("publish", PUBLISH, &first));
    publish_error(
        server.call("publish", PUBLISH, &changed),
        "CONFLICT",
        409,
        "higher version",
    );
    // Never disclose a conflict to a caller without publication rights.
    publish_error(
        server.call("publish", READ, &changed),
        "DENIED",
        401,
        "publish token",
    );
    // A valid publisher credential alone cannot admit an unregistered ID.
    package_for(root, "org.example.other", 1, "unlisted.cavetto", "sign.pk8");
    let unlisted = ["--package", "unlisted.cavetto", "--public", PUBLIC];
    publish_error(
        server.call("publish", PUBLISH, &unlisted),
        "DENIED",
        403,
        "operator",
    );
    server.stop();

    // Read back before retrying: a fresh upload could hide a missing object.
    let server = Server::new(root);
    let get = [
        "--id",
        ID,
        "--version",
        "1",
        "--public",
        PUBLIC,
        "--out",
        "saved.cavetto",
    ];
    assert_eq!(data(server.call("download", READ, &get)), info);
    assert_eq!(fs::read(root.join("saved.cavetto")).unwrap(), original);
    assert_eq!(data(server.call("publish", PUBLISH, &first)), info);
    let listing = data(server.call("list", READ, &[]));
    assert_eq!(listing["applications"], json!([info]));

    package(root, 2, "updated.cavetto", "sign.pk8");
    let update = ["--package", "updated.cavetto", "--public", PUBLIC];
    assert_eq!(data(server.call("publish", PUBLISH, &update))["version"], 2);
    server.stop();
}

#[test]
fn server_authenticates_bytes_and_never_replaces_an_immutable_version() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let a = package(root, 1, "a.cavetto", "sign.pk8");
    let b = package(root, 1, "b.cavetto", "sign.pk8");
    let other = package(root, 1, "other.cavetto", "other.pk8");
    let server = Server::new(root);
    let mut corrupt = a.clone();
    corrupt[1] ^= 1;
    assert_eq!(server.upload(1, corrupt), 422);
    assert_eq!(server.upload(1, other), 422);
    assert_eq!(server.upload(2, a.clone()), 422);
    let mut results = thread::scope(|scope| {
        let one = scope.spawn(|| server.upload(1, a));
        let two = scope.spawn(|| server.upload(1, b));
        [one.join().unwrap(), two.join().unwrap()]
    });
    results.sort();
    assert_eq!(results, [201, 409]);
    let objects = root.join("store/objects");
    assert_eq!(fs::read_dir(&objects).unwrap().count(), 1);
    server.stop();
    let mut wrong = serve(root, "127.0.0.1:0", "other.pub", READ);
    assert!(!wait_exit(&mut wrong));
    assert!(!root.join("ready.json").exists());
    let server = Server::new(root);
    let object = fs::read_dir(&objects)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(object, b"corrupt storage").unwrap();
    rejected(server.install("1", PUBLIC));
    assert!(!root.join("user").exists());
    server.stop();
    let mut damaged = serve(root, "127.0.0.1:0", PUBLIC, READ);
    assert!(!wait_exit(&mut damaged));
    assert!(!root.join("ready.json").exists());
}

#[test]
fn service_requires_local_separate_credentials_and_rejects_incomplete_uploads() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    for (bind, token) in [("0.0.0.0:0", READ), ("127.0.0.1:0", PUBLISH)] {
        let mut invalid = serve(root, bind, PUBLIC, token);
        assert!(!wait_exit(&mut invalid));
    }
    assert!(!root.join("ready.json").exists());
    let server = Server::new(root);
    let mut duplicate = serve(root, "127.0.0.1:0", PUBLIC, READ);
    assert!(!wait_exit(&mut duplicate));
    let address = server.url.strip_prefix("http://").unwrap();
    let token = fs::read_to_string(root.join(PUBLISH)).unwrap();
    for length in [256, app::MAX_PACKAGE_BYTES + 1] {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let request = format!(
            "POST /v1/apps/{ID}/1 HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {}\r\nContent-Type: application/octet-stream\r\nContent-Length: {length}\r\n\r\nshort",
            token.trim()
        );
        stream.write_all(request.as_bytes()).unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        assert!(!response.starts_with("HTTP/1.1 2"));
        assert!(!response.contains(token.trim()));
    }
    assert_eq!(
        data(server.call("list", READ, &[]))["applications"],
        json!([])
    );
    for url in [
        "http://example.org:9000",
        "http://127.0.0.1:1/path",
        "http://user@127.0.0.1:80",
        "http://0.0.0.0:4100",
    ] {
        rejected(
            command(root)
                .args(["registry", "list", "--url", url, "--token-file", READ])
                .output()
                .unwrap(),
        );
    }
    server.stop();
}

// Drive the actual CLI against an untrusted loopback endpoint so a
// successful validation cannot accidentally rely on the operator's server.
fn untrusted_response(root: &Path, args: &[&str], headers: &str, bytes: &[u8]) -> Output {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    thread::scope(|scope| {
        let request = scope.spawn(|| {
            command(root)
                .arg("registry")
                .args(args)
                .args(["--url", &url, "--token-file", READ])
                .output()
                .unwrap()
        });
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut socket = loop {
            if let Ok((socket, _)) = listener.accept() {
                break socket;
            }
            assert!(Instant::now() < deadline, "client did not connect");
            thread::sleep(Duration::from_millis(10));
        };
        socket.set_nonblocking(false).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        // Drain the entire request before interrupting the response. Closing
        // with unread POST bytes could simulate a reset before any reply.
        let mut reader = BufReader::new(&socket);
        let mut length = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some((key, value)) = line.split_once(':') {
                if key.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse::<usize>().unwrap();
                }
            }
        }
        reader.read_exact(&mut vec![0; length]).unwrap();
        socket.write_all(headers.as_bytes()).unwrap();
        socket.write_all(bytes).unwrap();
        drop(socket);
        request.join().unwrap()
    })
}

#[test]
fn publish_rejections_discard_private_response_details() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    package(root, 1, "private-app.cavetto", "sign.pk8");
    let args = [
        "publish",
        "--package",
        "private-app.cavetto",
        "--public",
        PUBLIC,
    ];
    for (status, code, hint) in [
        (409, "CONFLICT", "higher version"),
        (401, "DENIED", "publish token"),
        (403, "DENIED", "operator"),
        (422, "REJECTED", "rejected"),
    ] {
        let headers = format!(
            "HTTP/1.1 {status} private-msg\r\nX: private-header\r\nContent-Length: 12\r\n\r\n"
        );
        let output = untrusted_response(root, &args, &headers, b"private-body");
        publish_error(output, code, status, hint);
    }
}

#[test]
fn interrupted_responses_identify_the_operation_without_printing_remote_content() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    package(root, 2, "update.cavetto", "sign.pk8");
    let catalog = &["list"][..];
    let upload = &["publish", "--package", "update.cavetto", "--public", PUBLIC];
    let download = &[
        "download",
        "--public",
        PUBLIC,
        "--id",
        ID,
        "--version",
        "2",
        "--out",
        "received",
    ];
    for (args, mime, code) in [
        (catalog, "application/json", "REGISTRY_CATALOG_INTERRUPTED"),
        (upload, "application/json", "REGISTRY_PUBLISH_UNCONFIRMED"),
        (
            download,
            "application/octet-stream",
            "REGISTRY_DOWNLOAD_INTERRUPTED",
        ),
    ] {
        let partial =
            format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: 100\r\n\r\n");
        for (headers, body) in [("", &[][..]), (partial.as_str(), &b"private-body"[..])] {
            let output = untrusted_response(root, args, headers, body);
            assert_eq!(output.status.code(), Some(1));
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(error.starts_with(&format!("cavetto-dev error: {code}: ")));
            assert!(!error.contains("private-body") && !error.contains("127.0.0.1"));
            rejected(output);
            assert!(!root.join("received").exists());
        }
    }
}

#[test]
fn discovery_never_displays_explicit_direction_overrides_or_blank_application_names() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let listing = |name: &str| {
        let body = json!({"applications":[{
            "id":ID, "name":name, "version":1, "capabilities":["storage.app"],
            "publisher":"a".repeat(64), "digest":"b".repeat(64)
        }]})
        .to_string();
        let headers = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        untrusted_response(root, &["list"], &headers, body.as_bytes())
    };
    let valid = data(listing("ملاحظاتي 👩‍💻"));
    assert_eq!(valid["verified"], false);
    assert_eq!(valid["applications"][0]["name"], "ملاحظاتي 👩‍💻");
    for invalid in [
        "\u{200b}\u{feff}",
        "Notes\u{202e}trusted",
        "Notes\u{2028}publisher",
    ] {
        rejected(listing(invalid));
    }
}

#[test]
fn failed_redirected_or_substituted_downloads_do_not_touch_user_state() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let v1 = package(root, 1, "v1.cavetto", "sign.pk8");
    let profile = root.join("user");
    let mut core = Core::open_apps(&profile).unwrap();
    let key = app::read_public_key(&root.join(PUBLIC)).unwrap();
    core.import_app(&v1, &key).unwrap();
    let trial = core.begin_trusted_app(ID).unwrap();
    let record = core
        .spaces()
        .system_root
        .join("installs")
        .join(sha256(ID.as_bytes()))
        .join("record.json");
    drop(trial);
    drop(core);
    let before = fs::read(&record).unwrap();

    // This endpoint is intentionally untrusted. If the client follows the
    // redirect, even to another loopback address, this test observes it.
    let redirect = TcpListener::bind("127.0.0.1:0").unwrap();
    redirect.set_nonblocking(true).unwrap();
    let redirect_url = format!("http://{}/v1/apps/{ID}/2", redirect.local_addr().unwrap());
    let ok = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n";
    let responses = [
        (format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {redirect_url}\r\nContent-Length: 0\r\n\r\n"), &[][..]),
        (format!("{ok}Content-Length: {}\r\n\r\n", app::MAX_PACKAGE_BYTES + 1), &[]),
        (format!("{ok}Content-Length: {}\r\n\r\n", v1.len()), &v1[..48]),
        (format!("{ok}Content-Length: {}\r\n\r\n", v1.len()), &v1),
    ];
    for (headers, bytes) in responses {
        rejected(untrusted_response(
            root,
            &[
                "install",
                "--public",
                PUBLIC,
                "--id",
                ID,
                "--version",
                "2",
                "--data-dir",
                "user",
            ],
            &headers,
            bytes,
        ));
        // Opening this profile would recover the interrupted first launch.
        // A failed network or trust check must not even attempt that recovery.
        assert_eq!(fs::read(&record).unwrap(), before);
    }
    assert!(matches!(redirect.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
}

#[cfg(unix)]
#[test]
fn service_rejects_readable_secrets_and_preserves_foreign_ready_files() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let token = root.join(READ);
    fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!wait_exit(&mut serve(root, "127.0.0.1:0", PUBLIC, READ)));
    fs::set_permissions(&token, fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&token, root.join("alias.token")).unwrap();
    assert!(!wait_exit(&mut serve(
        root,
        "127.0.0.1:0",
        PUBLIC,
        "alias.token"
    )));

    let ready = root.join("ready.json");
    fs::write(&ready, b"another session").unwrap();
    assert!(!wait_exit(&mut serve(root, "127.0.0.1:0", PUBLIC, READ)));
    assert_eq!(fs::read(&ready).unwrap(), b"another session");
    fs::remove_file(&ready).unwrap();
    let mut server = Server::new(root);
    fs::write(&ready, b"replaced by owner").unwrap();
    assert!(Command::new("kill")
        .args(["-TERM", &server.child.id().to_string()])
        .status()
        .unwrap()
        .success());
    assert!(wait_exit(&mut server.child));
    assert_eq!(fs::read(ready).unwrap(), b"replaced by owner");
}

#[cfg(unix)]
#[test]
fn invitation_is_private_read_only_and_bound_to_one_listener() {
    use cavetto_registry_client::Client as Registry;
    use std::os::unix::fs::MetadataExt;
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let first = package(root, 1, "v1.cavetto", "sign.pk8");
    let access = root.join("desktop.access");
    let server = Server::start(root, &["--desktop-access", "desktop.access"]);
    assert_eq!(access.metadata().unwrap().mode() & 0o077, 0);
    let bytes = fs::read(&access).unwrap();
    let private: Value = serde_json::from_slice(&bytes).unwrap();
    let read = private["read"].as_str().unwrap();
    assert!(read.starts_with("cvdesk1_"));
    let public = fs::read_to_string(root.join("ready.json")).unwrap();
    assert!(!public.contains("cvdesk1_") && !public.contains("cvreg1_"));
    assert!(Registry::for_cli(&server.url, &access).is_err());
    let client = Registry::for_desktop(fs::File::open(&access).unwrap()).unwrap();
    assert_eq!(format!("http://{}", client.address()), server.url);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert!(runtime.block_on(client.list()).unwrap().is_empty());
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let unauthorized = http
        .post(format!("{}/v1/apps/{ID}/1", server.url))
        .bearer_auth(read)
        .header("content-type", "application/octet-stream")
        .body(first.clone())
        .send()
        .unwrap();
    assert_eq!(unauthorized.status().as_u16(), 401);
    assert_eq!(server.upload(1, first.clone()), 201);
    let listing = runtime.block_on(client.list()).unwrap();
    assert_eq!(listing.len(), 1);
    let fetch = || {
        runtime
            .block_on(client.download(listing[0].release().unwrap()))
            .unwrap()
    };
    assert!(fetch()
        .verify(&app::read_public_key(&root.join("other.pub")).unwrap())
        .is_err());
    let download = fetch()
        .verify(&app::read_public_key(&root.join(PUBLIC)).unwrap())
        .unwrap();
    assert_eq!(download.bytes, first);
    assert!(listing[0].matches(&download.info));
    let mut changed = listing[0].clone();
    changed.name = "Other".into();
    assert!(!changed.matches(&download.info));
    assert!(!root.join("profile").exists());
    server.stop();
    assert!(!access.exists());
    let next = Server::start(root, &["--desktop-access", "desktop.access"]);
    let old = http
        .get(format!("{}/v1/apps", next.url))
        .bearer_auth(read)
        .send()
        .unwrap();
    assert_eq!(old.status().as_u16(), 401);
    fs::write(&access, vec![b'!'; bytes.len()]).unwrap();
    next.stop();
    assert_eq!(fs::read(&access).unwrap(), vec![b'!'; bytes.len()]);
}

#[cfg(unix)]
#[test]
fn desktop_invitation_never_overwrites_or_leaks_into_the_store() {
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    fs::write(root.join("existing"), "keep").unwrap();
    for path in [
        "existing",
        "store/desktop.access",
        "store/objects/desktop.access",
    ] {
        let mut child = serve_with(
            root,
            "127.0.0.1:0",
            PUBLIC,
            READ,
            &["--desktop-access", path],
        );
        assert!(!wait_exit(&mut child));
        assert!(!root.join("ready.json").exists());
    }
    assert_eq!(fs::read(root.join("existing")).unwrap(), b"keep");
    assert!(!root.join("store/desktop.access").exists());
    assert!(!root.join("store/objects/desktop.access").exists());
}

#[cfg(unix)]
#[test]
fn shutdown_preserves_byte_identical_replacements_of_both_publications() {
    use same_file::Handle;
    let work = tempdir().unwrap();
    let root = work.path();
    setup(root);
    let mut server = Server::start(root, &["--desktop-access", "desktop.access"]);
    // The ready file is visible before its final identity check. A catalog
    // response confirms both publications passed their startup checks.
    assert_eq!(
        data(server.call("list", READ, &[]))["applications"],
        json!([])
    );
    let replacements = ["ready.json", "desktop.access"].map(|name| {
        let path = root.join(name);
        let different = root.join("owned-by-another-process");
        fs::copy(&path, &different).unwrap();
        let owner = Handle::from_path(&different).unwrap();
        fs::rename(&different, &path).unwrap();
        (path, owner)
    });
    assert!(Command::new("kill")
        .args(["-TERM", &server.child.id().to_string()])
        .status()
        .unwrap()
        .success());
    assert!(wait_exit(&mut server.child));
    for (path, owner) in replacements {
        assert_eq!(Handle::from_path(path).unwrap(), owner);
    }
}

#[cfg(unix)]
#[test]
fn shutdown_preserves_recreated_publication_and_retires_only_its_peer() {
    use same_file::Handle;
    use std::os::unix::fs::OpenOptionsExt;

    for (recreated, owned) in [
        ("ready.json", "desktop.access"),
        ("desktop.access", "ready.json"),
    ] {
        for identical in [true, false] {
            let work = tempdir().unwrap();
            let root = work.path();
            setup(root);
            let mut server = Server::start(root, &["--desktop-access", "desktop.access"]);
            // Wait for the listener to validate both files before unlinking either.
            assert_eq!(
                data(server.call("list", READ, &[]))["applications"],
                json!([])
            );
            let path = root.join(recreated);
            let mut bytes = fs::read(&path).unwrap();
            if !identical {
                bytes.fill(b'!');
            }
            // Unlike an atomic replacement, unlink first. Only the listener
            // should hold the old file open while the name is vacant.
            fs::remove_file(&path).unwrap();
            let mut replacement = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .unwrap();
            replacement.write_all(&bytes).unwrap();
            let owner = Handle::from_file(replacement).unwrap();
            assert!(root.join(owned).is_file());
            assert!(Command::new("kill")
                .args(["-TERM", &server.child.id().to_string()])
                .status()
                .unwrap()
                .success());
            assert!(wait_exit(&mut server.child));
            assert!(!root.join(owned).try_exists().unwrap());
            assert_eq!(Handle::from_path(&path).unwrap(), owner);
            // Do not print invitation bytes on failure.
            assert!(fs::read(&path).unwrap() == bytes);
        }
    }
}

// Like the desktop manager test, model only first-frame acknowledgement.
// Real CLI processes install the signed bytes. No SDK code or provider action runs.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires isolated X11, D-Bus notifications and gateway/linux-notifications"]
fn signed_update_consent() {
    use app::AccessChange::Restore;
    use cavetto_core::execution::SourceGeneration;

    for registry in [true, false] {
        let work = tempdir().unwrap();
        let root = work.path();
        setup(root);
        let server = registry.then(|| Server::new(root));
        let both = ["notifications", "clipboard"];
        for (version, capabilities) in [
            (1, &[][..]),
            (2, &both[..]),
            (3, &both[..]),
            (4, &both[..1]),
            (5, &both[..]),
        ] {
            let file = version.to_string();
            let bytes = signed(root, version, &file, "sign.pk8", capabilities);
            if let Some(server) = &server {
                assert_eq!(server.upload(version, bytes), 201);
            }
        }
        let install = |version: &str, key: &str| {
            if let Some(server) = &server {
                server.install(version, key)
            } else {
                command(root)
                    .args([
                        "package",
                        "install",
                        "--package",
                        version,
                        "--public",
                        key,
                        "--data-dir",
                        "user",
                    ])
                    .output()
                    .unwrap()
            }
        };
        let profile = root.join("user");
        let open = || Core::open_apps(&profile).unwrap();
        let confirm = || {
            let mut core = open();
            let app = core.begin_trusted_app(ID).unwrap();
            assert!(app.needs_confirmation);
            core.confirm_app(&app).unwrap();
            app.installation.clone()
        };
        let update = |version| {
            data(install(version, PUBLIC));
            confirm()
        };
        let state =
            |cap| serde_json::to_value(open().review_app_access(ID, cap).unwrap().state()).unwrap();
        let allow = |cap| {
            let mut core = open();
            let review = core.review_app_access(ID, cap).unwrap();
            assert_eq!(review.change(), Some(Restore));
            core.apply_app_access(review, Restore).unwrap();
        };
        let decisions = || {
            let app = open().begin_trusted_app(ID).unwrap();
            let (owner, _) = SourceGeneration::prepare_installed(&app).unwrap();
            both.map(|cap| owner.gateway().permissions().decision_time(cap).unwrap())
        };

        let installation = update("1");
        assert_eq!(update("2"), installation);
        assert_eq!(
            both.map(state),
            [json!("not_requested"), json!("not_requested")]
        );
        for cap in both {
            allow(cap);
        }
        let saved = decisions();
        open().rollback(ID).unwrap();
        // Inspection, a wrong pin, a busy VM and a failed storage snapshot
        // must leave both decisions intact even though v1 omits them.
        data(
            command(root)
                .args(["package", "verify", "--package", "2", "--public", PUBLIC])
                .output()
                .unwrap(),
        );
        rejected(install("2", "other.pub"));
        open().set_app_enabled(ID, false).unwrap();
        rejected(install("2", PUBLIC));
        open().set_app_enabled(ID, true).unwrap();
        let app = open().begin_trusted_app(ID).unwrap();
        rejected(install("2", PUBLIC));
        let large = app.sandbox_dir.join("large.bin");
        let (owner, _) = SourceGeneration::prepare_installed(&app).unwrap();
        drop(app);
        // The installation is idle, but another authority lease is still live.
        rejected(install("2", PUBLIC));
        drop(owner);
        fs::File::create(&large)
            .unwrap()
            .set_len((32 << 20) + 1)
            .unwrap();
        rejected(install("2", PUBLIC));
        fs::remove_file(large).unwrap();
        assert_eq!(decisions(), saved);
        assert_eq!(update("2"), installation);
        assert_eq!(
            both.map(state),
            [json!("denied"), json!("denied")],
            "registry={registry}"
        );

        allow("notifications");
        let choices = decisions();
        assert_eq!(update("3"), installation);
        assert_eq!(decisions(), choices);
        assert_eq!(state("notifications"), "granted");
        assert_eq!(state("clipboard"), "denied");
        allow("clipboard");
        data(install("4", PUBLIC));
        let pending = open().install_status(ID).unwrap().unwrap();
        assert!(pending.needs_confirmation);
        rejected(install("5", PUBLIC));
        assert_eq!(open().install_status(ID).unwrap().unwrap(), pending);
        assert_eq!(confirm(), installation);
        assert_eq!(update("5"), installation);
        assert_eq!(state("notifications"), "granted");
        assert_eq!(state("clipboard"), "denied");
    }
}

// Real local CLI and registry processes install the signed bytes. Support and
// decisions below are synthetic; no desktop service or SDK code is invoked.
#[test]
fn signed_update_consent_with_synthetic_support() {
    use cavetto_core::execution::SourceGeneration;

    for registry in [true, false] {
        let work = tempdir().unwrap();
        let root = work.path();
        setup(root);
        let server = registry.then(|| Server::new(root));
        let both = ["notifications", "clipboard"];
        for (version, capabilities) in [
            (1, &[][..]),
            (2, &both[..]),
            (3, &both[..]),
            (4, &both[..1]),
            (5, &both[..]),
        ] {
            let file = version.to_string();
            let bytes = signed(root, version, &file, "sign.pk8", capabilities);
            if let Some(server) = &server {
                assert_eq!(server.upload(version, bytes), 201);
            }
        }
        let install = |version: &str, key: &str| {
            if let Some(server) = &server {
                server.install(version, key)
            } else {
                command(root)
                    .args([
                        "package",
                        "install",
                        "--package",
                        version,
                        "--public",
                        key,
                        "--data-dir",
                        "user",
                    ])
                    .output()
                    .unwrap()
            }
        };
        let profile = root.join("user");
        let open = || Core::open_apps(&profile).unwrap();
        let confirm = || {
            let mut core = open();
            let app = core.begin_trusted_app(ID).unwrap();
            assert!(app.needs_confirmation);
            core.confirm_app(&app).unwrap();
            app.installation.clone()
        };
        let update = |version| {
            data(install(version, PUBLIC));
            confirm()
        };
        let synthetic = |cap: &str, grant: bool| {
            let app = open().begin_trusted_app(ID).unwrap();
            let (owner, _) = SourceGeneration::prepare_installed(&app).unwrap();
            let gateway = owner.gateway();
            gateway.permissions().register_capability(
                serde_json::from_value(json!({
                    "id": cap, "category": "test", "requires_permission": true,
                    "description": "synthetic upgrade consent",
                }))
                .unwrap(),
                serde_json::from_value(json!({"status":"supported", "backend":"synthetic"}))
                    .unwrap(),
            );
            if grant {
                gateway
                    .grant(
                        owner.subject().generation(),
                        cap,
                        serde_json::from_value(json!({"kind":"persistent"})).unwrap(),
                    )
                    .unwrap();
            }
            let state = gateway
                .permissions()
                .list_capabilities()
                .into_iter()
                .find(|(desc, _, _)| desc.id == cap)
                .unwrap()
                .2;
            serde_json::to_value(state).unwrap()
        };
        let state = |cap| synthetic(cap, false);
        let allow = |cap| {
            synthetic(cap, true);
        };
        let decisions = || {
            let app = open().begin_trusted_app(ID).unwrap();
            let (owner, _) = SourceGeneration::prepare_installed(&app).unwrap();
            both.map(|cap| owner.gateway().permissions().decision_time(cap).unwrap())
        };

        let installation = update("1");
        assert_eq!(update("2"), installation);
        assert_eq!(
            both.map(state),
            [json!("not_requested"), json!("not_requested")]
        );
        for cap in both {
            allow(cap);
        }
        let saved = decisions();
        open().rollback(ID).unwrap();
        // Inspection, a wrong pin, a busy VM and a failed storage snapshot
        // must leave both decisions intact even though v1 omits them.
        data(
            command(root)
                .args(["package", "verify", "--package", "2", "--public", PUBLIC])
                .output()
                .unwrap(),
        );
        rejected(install("2", "other.pub"));
        open().set_app_enabled(ID, false).unwrap();
        rejected(install("2", PUBLIC));
        open().set_app_enabled(ID, true).unwrap();
        let app = open().begin_trusted_app(ID).unwrap();
        rejected(install("2", PUBLIC));
        let large = app.sandbox_dir.join("large.bin");
        let (owner, _) = SourceGeneration::prepare_installed(&app).unwrap();
        drop(app);
        // The installation is idle, but another authority lease is still live.
        rejected(install("2", PUBLIC));
        drop(owner);
        fs::File::create(&large)
            .unwrap()
            .set_len((32 << 20) + 1)
            .unwrap();
        rejected(install("2", PUBLIC));
        fs::remove_file(large).unwrap();
        assert_eq!(decisions(), saved);
        assert_eq!(update("2"), installation);
        assert_eq!(
            both.map(state),
            [json!("denied"), json!("denied")],
            "registry={registry}"
        );

        allow("notifications");
        let choices = decisions();
        assert_eq!(update("3"), installation);
        assert_eq!(decisions(), choices);
        assert_eq!(state("notifications"), "granted");
        assert_eq!(state("clipboard"), "denied");
        allow("clipboard");
        data(install("4", PUBLIC));
        let pending = open().install_status(ID).unwrap().unwrap();
        assert!(pending.needs_confirmation);
        rejected(install("5", PUBLIC));
        assert_eq!(open().install_status(ID).unwrap().unwrap(), pending);
        assert_eq!(confirm(), installation);
        assert_eq!(update("5"), installation);
        assert_eq!(state("notifications"), "granted");
        assert_eq!(state("clipboard"), "denied");
    }
}
