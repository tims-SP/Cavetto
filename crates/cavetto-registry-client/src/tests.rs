//! Spec: docs/specs/runtime-and-core.md (CON-INSTALL-TRUST).
use super::*;
use serde_json::json;
use std::fs::{self, File};

const APP: &str = "org.example.journal";
const ENDPOINT: &str = "http://127.0.0.1:6832";

#[test]
fn release_uses_one_canonical_identity_from_discovery_through_download() {
    let release = Release::parse(APP, "137").unwrap();
    assert_eq!(release.route(), "/v1/apps/org.example.journal/137");
    for version in ["", "0", "01", " 1", "+1", "9007199254740992", "1/"] {
        assert!(Release::parse(APP, version).is_none());
    }
    for id in [
        "",
        "org.Example.app",
        "org.example/app",
        "org.example?query",
    ] {
        assert!(Release::parse(id, "1").is_none());
    }
}

#[test]
fn only_local_endpoints_without_extra_url_components_are_accepted() {
    let ipv4 = credential::address(ENDPOINT).unwrap();
    assert_eq!(credential::address(&format!("{ENDPOINT}/")).unwrap(), ipv4);
    let ipv6 = credential::address("http://[::1]:6832").unwrap();
    assert!(ipv6.is_ipv6() && ipv6.ip().is_loopback());
    for input in [
        "http://localhost:6832",
        "http://192.0.2.1:6832",
        "http://0.0.0.0:6832",
        "http://127.0.0.1:0",
        "http://127.0.0.1:6832/publish",
        "http://[::1%3]:6832",
        "http://127.0.0.1:6832?other",
        "http://user@127.0.0.1:6832",
    ] {
        assert!(credential::address(input).is_err());
    }
}

#[test]
fn catalog_metadata_is_checked_as_a_whole_before_selecting_a_release() {
    let valid = json!({
        "id": APP, "version": 1, "name": "日记", "publisher": "1".repeat(64),
        "capabilities": ["storage.app"], "digest": "a".repeat(64)
    });
    let parse = |entries: Vec<serde_json::Value>| {
        catalog(&serde_json::to_vec(&json!({"applications":entries})).unwrap())
    };
    assert_eq!(parse(vec![valid.clone()]).unwrap().len(), 1);
    let mut next = valid.clone();
    next["version"] = json!(2);
    let rows = parse(vec![next.clone(), valid.clone()]).unwrap();
    assert_eq!(serde_json::to_value(&rows[0]).unwrap(), next);
    assert_eq!(serde_json::to_value(&rows[1]).unwrap(), valid);
    assert_eq!(
        rows[0].release().unwrap().route(),
        "/v1/apps/org.example.journal/2"
    );
    assert!(parse(vec![valid.clone(), valid.clone()]).is_err());
    for (key, value) in [
        ("version", json!(0)),
        ("version", json!(9_007_199_254_740_992_u64)),
        ("name", json!("hidden\u{202e}")),
        ("capabilities", json!(["storage.app", "storage.app"])),
        ("url", json!("http://example.org")),
        ("digest", json!("A".repeat(64))),
        ("publisher", json!("1".repeat(63))),
    ] {
        let mut bad = valid.clone();
        bad["version"] = json!(2);
        bad[key] = value;
        assert!(parse(vec![valid.clone(), bad]).is_err(), "{key}");
    }
    let mut entries: Vec<_> = (1..=MAX_RELEASES)
        .map(|number| {
            let mut entry = valid.clone();
            entry["version"] = json!(number);
            entry
        })
        .collect();
    assert_eq!(parse(entries.clone()).unwrap().len(), MAX_RELEASES);
    let mut extra = valid;
    extra["version"] = json!(MAX_RELEASES + 1);
    entries.push(extra);
    assert!(parse(entries).is_err());
}

#[test]
fn invitation_and_cli_credentials_are_disjoint_and_failures_are_redacted() {
    let location = tempfile::NamedTempFile::new().unwrap();
    let path = location.path();
    let load = || Client::for_desktop(File::open(path).unwrap());
    let secret = "a".repeat(64);
    let cli = format!("cvreg1_{secret}");
    let read = format!("{DESKTOP_PREFIX}{secret}");
    let invitation = json!({"url":ENDPOINT,"read":read});
    fs::write(path, invitation.to_string()).unwrap();
    assert_eq!(
        load().unwrap().address(),
        credential::address(ENDPOINT).unwrap()
    );
    assert!(Client::for_cli(ENDPOINT, path).is_err());
    fs::write(path, format!("{cli}\n")).unwrap();
    assert!(Client::for_cli(ENDPOINT, path).is_ok());
    for payload in [
        cli.clone(),
        json!({"url":ENDPOINT,"read":cli}).to_string(),
        json!({"url":ENDPOINT,"read":read,"other":secret}).to_string(),
        json!({"url":secret,"read":read}).to_string(),
        format!("{invitation}{}", " ".repeat(513)),
    ] {
        fs::write(path, payload).unwrap();
        let reason = format!("{:#}", load().err().expect("invalid invitation accepted"));
        assert!(!reason.contains(&secret) && !reason.contains(path.to_str().unwrap()));
    }
}

#[test]
#[cfg(unix)]
fn a_private_credential_must_still_be_private_at_open_time() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("read");
    let extra = directory.path().join("other");
    let load = || Client::for_desktop(File::open(&path).unwrap());
    let one = json!({"url":ENDPOINT,"read":format!("{DESKTOP_PREFIX}{}", "1".repeat(64))});
    fs::write(&path, one.to_string()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    assert!(load().is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(load().is_ok());
    fs::hard_link(&path, &extra).unwrap();
    assert!(load().is_err());
    fs::remove_file(&extra).unwrap();
    fs::write(&path, format!("cvreg1_{}", "2".repeat(64))).unwrap();
    symlink(&path, &extra).unwrap();
    assert!(Client::for_cli(ENDPOINT, &path).is_ok());
    assert!(Client::for_cli(ENDPOINT, &extra).is_err());
}
