use super::*;

const ARCHIVE: &[u8] = b"exact verified bytes from the same release";

#[test]
fn first_install_creates_an_owner_only_staging_directory() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    let stage = Stage::prepare(system.path(), "app", "publisher", "digest", ARCHIVE)?;
    let metadata = fs::metadata(stage.path())?;
    assert_eq!(metadata.mode() & 0o777, 0o700);
    assert_eq!(metadata.uid(), fs::metadata(system.path())?.uid());
    Ok(())
}

fn partial(system: &Path, key: &str) -> io::Result<PathBuf> {
    let prefix = prepare(system, key, ARCHIVE)?;
    let mut dir = staging_dir(system, &prefix)?;
    let directory = open_dir(dir.path())?;
    let mut writer = Writer::begin(&mut dir, &directory)?
        .ok_or_else(|| io::Error::other("expected a private stage with stable file identities"))?;
    writer.pending.write_all(&ARCHIVE[..15])?;
    writer.pending.sync_all()?;
    Ok(dir.path().to_path_buf())
}

#[test]
fn replacing_the_staging_name_after_admission_does_not_receive_writer_files() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    let mut stage = Stage::prepare(system.path(), "app", "publisher", "digest", ARCHIVE)?;
    stage.check_directory()?;
    let name = stage.path().to_path_buf();
    fs::rename(&name, system.path().join("original"))?;
    fs::create_dir(&name)?;
    // Model the handoff between checking the stage and writing its files.
    let _result = write_owned_fragment(
        &mut stage.temp,
        stage.directory.as_file(),
        &name.join("release.bin"),
        ARCHIVE,
    );
    assert!(fs::read_dir(&name)?.next().is_none());
    assert!(stage.check_directory().is_err());
    Ok(())
}

#[test]
fn first_write_refuses_unproven_entries() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    for name in [PENDING, OWNER, "release.bin", "neighbor"] {
        let mut stage = Stage::prepare(system.path(), "app", "publisher", "digest", ARCHIVE)?;
        let archive = stage.path().join("release.bin");
        let existing = stage.path().join(name);
        fs::write(&existing, ARCHIVE)?;
        let original = same_file::Handle::from_path(&existing)?;
        let error = stage.write_archive(&archive, ARCHIVE).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&existing)?, ARCHIVE);
        assert_eq!(same_file::Handle::from_path(&existing)?, original);
        assert_eq!(fs::read_dir(stage.path())?.count(), 1);
    }
    Ok(())
}

#[test]
fn first_write_keeps_unmarked_partial_on_retry() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    let start = || Stage::prepare(system.path(), "app", "publisher", "digest", ARCHIVE);
    let abandoned = start()?;
    let pending = abandoned.path().join(PENDING);
    fs::write(&pending, &ARCHIVE[..15])?;
    let original = same_file::Handle::from_path(&pending)?;
    drop(abandoned);

    let mut next = start()?;
    let archive = next.path().join("release.bin");
    next.write_archive(&archive, ARCHIVE)?;
    assert_eq!(fs::read(archive)?, ARCHIVE);
    assert_eq!(fs::read(&pending)?, &ARCHIVE[..15]);
    assert_eq!(same_file::Handle::from_path(&pending)?, original);
    Ok(())
}

#[test]
fn retry_reclaims_only_the_same_owned_partial() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    let root = system.path();
    let key = digest(b"original app, publisher and package");
    let foreign_key = digest(b"same app, different publisher and package");
    let first = partial(root, &key)?;
    let other = partial(root, &foreign_key)?;
    let unknown = root.join(".install-historical");
    fs::create_dir(&unknown)?;
    fs::write(unknown.join(PENDING), &ARCHIVE[..15])?;

    let second = partial(root, &key)?;
    assert!(!first.try_exists()?);
    assert!(second.join(PENDING).is_file());
    prepare(root, &key, ARCHIVE)?;
    assert!(!second.try_exists()?);
    assert_eq!(fs::read(unknown.join(PENDING))?, &ARCHIVE[..15]);
    assert_eq!(fs::read(other.join(PENDING))?, &ARCHIVE[..15]);
    Ok(())
}

#[test]
fn disposal_keeps_same_content_replacement_after_inspection() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    let root = system.path();
    let key = digest(b"original app, publisher and package");
    let path = partial(root, &key)?;
    let system_fd = open_dir(root)?;
    let fragment = Fragment::inspect(&system_fd, &path, &key, ARCHIVE).unwrap();
    let current = path.join(PENDING);
    let original = root.join("verified-first-writer");
    fs::rename(&current, &original)?;
    fs::copy(&original, &current)?;
    let replacement = same_file::Handle::from_path(&current)?;
    assert_ne!(replacement, same_file::Handle::from_path(&original)?);

    fragment.retire(&system_fd, &path, &key, ARCHIVE)?;
    assert_eq!(fs::read(&current)?, &ARCHIVE[..15]);
    assert_eq!(same_file::Handle::from_path(&current)?, replacement);
    assert!(path.join(OWNER).is_file());
    Ok(())
}

#[test]
fn preparation_failure_preserves_an_unknown_file() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    let root = system.path();
    let key = digest(b"original app, publisher and package");
    let prefix = prepare(root, &key, ARCHIVE)?;
    let mut dir = staging_dir(root, &prefix)?;
    let unknown = dir.path().join(PENDING);
    fs::write(&unknown, b"unknown file")?;
    let directory = open_dir(dir.path())?;
    let error = match Writer::begin(&mut dir, &directory) {
        Err(error) => error,
        Ok(_) => panic!("unexpectedly accepted an existing file"),
    };
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    drop(dir);
    assert_eq!(fs::read(unknown)?, b"unknown file");
    Ok(())
}

#[test]
fn complete_ready_file_and_existing_destination_are_kept() -> io::Result<()> {
    let system = tempfile::tempdir()?;
    let root = system.path();
    let key = digest(b"original app, publisher and package");
    let prefix = prepare(root, &key, ARCHIVE)?;
    let mut dir = staging_dir(root, &prefix)?;
    let directory = open_dir(dir.path())?;
    let mut writer = Writer::begin(&mut dir, &directory)?.unwrap();
    writer.pending.write_all(ARCHIVE)?;
    writer.pending.sync_all()?;
    let pending = dir.path().join(PENDING);
    let ready = root.join("existing");
    fs::write(&ready, ARCHIVE)?;
    assert_eq!(
        rename_new(&pending, &ready).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );

    prepare(root, &key, ARCHIVE)?;
    assert_eq!(fs::read(pending)?, ARCHIVE);
    assert_eq!(fs::read(ready)?, ARCHIVE);
    Ok(())
}
