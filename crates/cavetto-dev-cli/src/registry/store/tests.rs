//! Signed objects that reached their final path before the index was updated.
use super::*;
use cavetto_install::{foundation::generate_key, sha256};

const ID: &str = "org.example.notes";

fn options(root: &Path) -> Serve {
    let public = root.join("publisher.pub");
    generate_key(&root.join("sign.pk8"), &public).unwrap();
    Serve {
        root: root.join("store"),
        listen: "127.0.0.1:0".parse().unwrap(),
        trust: vec![format!("{ID}={}", public.display())],
        publish_token_file: root.join("publish.token"),
        read_token_file: root.join("read.token"),
        ready_file: None,
        desktop_access: None,
    }
}

fn package(root: &Path, version: u64, name: &str) -> Vec<u8> {
    let source = format!("const label = '{name}';");
    let digest = sha256(source.as_bytes());
    let manifest = json!({
        "artifact_id":ID, "version":version, "name":"Notes", "capabilities":["storage.app"],
        "build_profile":"release", "artifact_format":"source_js", "framework":"solid",
        "artifact_digest":digest, "code_revision":format!("rev-{}", &digest[..12]),
        "sourcemap_file":null, "sourcemap_digest":null, "modules":[]
    });
    let dist = root.join("dist");
    fs::create_dir_all(&dist).unwrap();
    fs::write(dist.join("app.js"), source).unwrap();
    fs::write(dist.join("app.js.manifest.json"), manifest.to_string()).unwrap();
    let output = root.join(name);
    app::pack(&dist, &root.join("sign.pk8"), &output).unwrap();
    fs::read(output).unwrap()
}

#[test]
fn retry_recovers_the_signed_object_once_even_if_a_conflict_arrives_first() {
    for conflict_first in [false, true] {
        let work = tempfile::tempdir().unwrap();
        let options = options(work.path());
        let original = package(work.path(), 1, "original");
        let changed = package(work.path(), 1, "changed");
        let release = Release::new(ID, 1).unwrap();
        let mut store = Store::open(&options).unwrap();
        let path = store.root.join(filename(&release));
        write_new(&path, &original).unwrap();
        if conflict_first {
            assert_eq!(
                store.publish(release.clone(), &changed),
                Err(StatusCode::CONFLICT)
            );
        }
        for _ in 0..2 {
            assert_eq!(
                store.publish(release.clone(), &original),
                Ok((StatusCode::OK, sha256(&original)))
            );
        }
        assert_eq!(store.used, original.len() as u64);
        assert_eq!(store.download(&release).unwrap(), original);
        let catalog = store.list().unwrap();
        drop(store);
        let reopened = Store::open(&options).unwrap();
        assert_eq!(reopened.list().unwrap(), catalog);
        assert_eq!(reopened.used, original.len() as u64);
        assert_eq!(reopened.download(&release).unwrap(), original);
    }
}

#[test]
fn corrupt_unindexed_object_is_neither_admitted_nor_replaced() {
    let work = tempfile::tempdir().unwrap();
    let options = options(work.path());
    let original = package(work.path(), 1, "original");
    let release = Release::new(ID, 1).unwrap();
    let mut store = Store::open(&options).unwrap();
    let path = store.root.join(filename(&release));
    let mut damaged = original.clone();
    damaged[0] ^= 1;
    write_new(&path, &damaged).unwrap();
    assert_eq!(
        store.publish(release.clone(), &original),
        Err(StatusCode::INTERNAL_SERVER_ERROR)
    );
    assert_eq!(store.used, 0);
    assert_eq!(store.download(&release), Err(StatusCode::NOT_FOUND));
    assert_eq!(fs::read(path).unwrap(), damaged);
    drop(store);
    assert!(Store::open(&options).is_err());
}

#[test]
fn an_unconfirmed_release_counts_before_a_different_version_is_admitted() {
    let work = tempfile::tempdir().unwrap();
    let options = options(work.path());
    let first = package(work.path(), 1, "first");
    let next = package(work.path(), 2, "next");
    let release = Release::new(ID, 1).unwrap();
    let second = Release::new(ID, 2).unwrap();
    let mut store = Store::open(&options).unwrap();
    // Model the post-persist failure with one byte too little for both files.
    store.used = MAX_STORAGE - (first.len() + next.len()) as u64 + 1;
    write_new(&store.root.join(filename(&release)), &first).unwrap();
    store.unconfirmed = Some(release.clone());
    assert_eq!(
        store.publish(second.clone(), &next),
        Err(StatusCode::INSUFFICIENT_STORAGE)
    );
    assert_eq!(store.download(&release).unwrap(), first);
    assert!(!store.root.join(filename(&second)).try_exists().unwrap());
    assert_eq!(
        store.publish(release, &first),
        Ok((StatusCode::OK, sha256(&first)))
    );
    assert_eq!(store.used, MAX_STORAGE - next.len() as u64 + 1);
}
