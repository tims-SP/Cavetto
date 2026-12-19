use super::Directory;
use std::{fs, path::Path};
use tempfile::tempdir;

#[test]
fn reviewed_replacement_or_fresh_create_only() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    assert!(Directory::open_selected(Path::new(".")).is_err());
    let dir = Directory::open_selected(&root).unwrap();
    fs::create_dir(root.join("set")).unwrap();
    let set = dir.child(Path::new("./set")).unwrap();
    set.publish("frame", None, b"one").unwrap();
    assert!(set.publish("frame", None, b"two").is_err());
    assert!(set.publish("frame", Some(b"bad"), b"two").is_err());
    assert!(set.read("frame", 2).is_err());
    assert_eq!(set.read("frame", 3).unwrap(), b"one");
    set.publish("frame", Some(b"one"), b"two").unwrap();
    assert_eq!(set.read("frame", 3).unwrap(), b"two");
    assert_eq!(fs::read_dir(root.join("set")).unwrap().count(), 1);
    assert!(set.child(Path::new("..")).is_err());
    assert!(set.child(&root).is_err());
    for leaf in ["../frame", "a/b", "a\\b", ".cavetto-publish-lock"] {
        assert!(set.publish(leaf, None, b"bad").is_err());
        assert!(set.read(leaf, 8).is_err());
    }
}

#[test]
fn linked_or_substituted_files_are_never_read_or_updated() {
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let directory = Directory::open_selected(&root).unwrap();
    fs::write(root.join("private"), b"old").unwrap();
    fs::hard_link(root.join("private"), root.join("linked")).unwrap();
    assert!(directory.read("linked", 3).is_err());
    assert!(directory.publish("linked", Some(b"old"), b"bad").is_err());
    assert_eq!(fs::read(root.join("private")).unwrap(), b"old");
    assert_eq!(fs::read(root.join("linked")).unwrap(), b"old");
}

#[cfg(unix)]
#[test]
fn never_follow_intermediate_or_replaced_directories() {
    use std::os::unix::fs::symlink;
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join("safe")).unwrap();
    fs::create_dir(root.join("outside")).unwrap();
    fs::write(root.join("outside/private"), b"old").unwrap();
    symlink("../outside", root.join("safe/alias")).unwrap();
    symlink("../outside/private", root.join("safe/file")).unwrap();
    let safe = Directory::open_selected(&root.join("safe")).unwrap();
    assert!(Directory::open_selected(&root.join("safe/alias")).is_err());
    assert!(safe.child(Path::new("alias")).is_err());
    assert!(safe.read("file", 10).is_err());
    assert!(safe.publish("file", Some(b"old"), b"evil").is_err());
    assert!(safe.publish("file", None, b"evil").is_err());
    fs::rename(root.join("safe"), root.join("moved")).unwrap();
    symlink("outside", root.join("safe")).unwrap();
    safe.publish("new", None, b"created").unwrap();
    assert_eq!(fs::read(root.join("moved/new")).unwrap(), b"created");
    assert!(!root.join("outside/new").exists());
    assert_eq!(fs::read(root.join("outside/private")).unwrap(), b"old");
}

#[cfg(windows)]
#[test]
fn reject_device_names_and_alternate_streams() {
    let temp = tempdir().unwrap();
    let directory = Directory::open_selected(&temp.path().canonicalize().unwrap()).unwrap();
    for file in [
        "foo:other",
        "AUX.txt",
        "LPT1",
        "a.",
        "foo ",
        "CONIN$",
        "COM¹.txt",
    ] {
        assert!(directory.publish(file, None, b"bad").is_err());
        assert!(directory.read(file, 1).is_err());
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn no_blocking_open_or_replacement_of_a_fifo() {
    use rustix::fs::{mkfifoat, Mode, CWD};
    let temp = tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let dir = Directory::open_selected(&root).unwrap();
    mkfifoat(CWD, root.join("fifo"), Mode::RWXU).unwrap();
    assert!(dir.read("fifo", 10).is_err());
    assert!(dir.publish("fifo", Some(b""), b"evil").is_err());
    assert!(dir.publish("fifo", None, b"evil").is_err());
}

#[test]
fn concurrent_updates_must_review_the_winning_revision_again() {
    let temp = tempdir().unwrap();
    let dir = Directory::open_selected(&temp.path().canonicalize().unwrap()).unwrap();
    dir.publish("frame", None, b"old").unwrap();
    let barrier = std::sync::Barrier::new(2);
    let update = |new: &'static [u8]| {
        barrier.wait();
        dir.publish("frame", Some(b"old"), new)
    };
    std::thread::scope(|threads| {
        let one = threads.spawn(|| update(b"one"));
        let two = threads.spawn(|| update(b"two"));
        assert_ne!(one.join().unwrap().is_ok(), two.join().unwrap().is_ok());
    });
    assert!(matches!(
        dir.read("frame", 3).unwrap().as_slice(),
        b"one" | b"two"
    ));
}
