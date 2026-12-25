use super::*;

fn isolated(test: impl FnOnce(&Path, RuntimeReadyDescriptor) -> io::Result<()>) -> io::Result<()> {
    let pid = std::process::id();
    let id = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let dir = env::temp_dir().join(format!("cavetto-discovery-{pid}-{id}"));
    fs::create_dir(&dir)?;
    let desc = RuntimeReadyDescriptor {
        schema: READY_SCHEMA.into(),
        rpc_endpoint: "http://127.0.0.1:1234".into(),
        preview_url: None,
        runtime_process_instance_id: "process-1".into(),
        session_id: "session-1".into(),
        target_environment_id: "test".into(),
        app_id: "reader".into(),
        generation_id: "gen-1".into(),
        engine: "spidermonkey".into(),
        framework: "solid".into(),
        build_profile: "debug".into(),
        tls: false,
        pid,
        written_at_utc: "2026-12-19T00:00:00Z".into(),
    };
    let result = test(&dir, desc);
    fs::remove_dir_all(dir)?;
    result
}

#[test]
fn first_publication_creates_missing_parents_before_opening_records() -> io::Result<()> {
    isolated(|dir, desc| {
        let registry = dir.join("runtime/new/targets");
        let explicit = dir.join("launcher/new/ready.json");
        let target = registry.join(format!("target-{}.json", desc.pid));
        assert!(!registry.try_exists()?);
        assert!(!explicit.parent().unwrap().try_exists()?);
        let owner = ControlPublication::publish_in(&registry, &desc, Some(&explicit), None)?;
        for path in [&target, &explicit] {
            assert_eq!(load_ready_file(path).unwrap().session_id, desc.session_id);
        }
        assert!(!credential_path(&registry, desc.pid).try_exists()?);
        drop(owner);
        assert!(!explicit.try_exists()? && !target.try_exists()?);
        Ok(())
    })
}

#[test]
fn only_an_exact_private_registration_can_authorize_a_local_client() -> io::Result<()> {
    isolated(|dir, desc| {
        let registry = dir.join("registry");
        let explicit = dir.join("project/runtime.json");
        let token = "private-control-test";
        let publication =
            ControlPublication::publish_in(&registry, &desc, Some(&explicit), Some(token.into()))?;
        let registered = load_ready_file(&explicit).unwrap();
        assert!(!fs::read_to_string(&explicit)?.contains(token));
        assert!(!registered.connection_info().to_string().contains(token));
        assert_eq!(
            credential_in(&registry, &registered).as_deref(),
            Some(token)
        );
        for endpoint in [
            "http://127.0.0.1:5",
            "http://[::1]:1234",
            "https://example.com/",
        ] {
            let mut other = registered.clone();
            other.rpc_endpoint = endpoint.into();
            assert!(credential_in(&registry, &other).is_none());
        }
        let mut other = registered;
        other.session_id = "session-2".into();
        assert!(credential_in(&registry, &other).is_none());
        let new = ControlPublication::publish_in(
            &registry,
            &other,
            Some(&explicit),
            Some("another".into()),
        )?;
        drop(publication);
        assert_eq!(load_ready_file(&explicit).unwrap().session_id, "session-2");
        assert!(credential_in(&registry, &desc).is_none());
        assert_eq!(credential_in(&registry, &other).as_deref(), Some("another"));
        drop(new);
        assert!(!explicit.exists());
        assert_eq!(fs::read_dir(&registry)?.count(), 0);
        Ok(())
    })
}

#[test]
fn unrelated_or_invalid_launcher_files_survive_registration_and_pruning() -> io::Result<()> {
    isolated(|dir, desc| {
        let path = dir.join("target-user.json");
        fs::write(&path, "user data")?;
        let res = ControlPublication::publish_in(dir, &desc, Some(&path), Some("secret".into()));
        assert!(res.is_err());
        assert!(discover_ready_targets(dir, true).is_empty());
        assert_eq!(fs::read_to_string(&path)?, "user data");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
        Ok(())
    })
}

#[test]
fn unregistered_and_nonlocal_servers_cannot_supply_discovery_tokens() -> io::Result<()> {
    isolated(|dir, mut desc| {
        let registration = ControlPublication::publish_in(dir, &desc, None, None)?;
        assert!(credential_in(dir, &desc).is_none());
        drop(registration);
        for endpoint in [
            "http://0.0.0.0:1",
            "http://127.0.0.1:2@elsewhere",
            "http://host:80",
            "http://127.0.0.1:0",
            "http://127.0.0.1:80/route",
            "https://[::]:443",
        ] {
            desc.rpc_endpoint = endpoint.into();
            assert!(
                ControlPublication::publish_in(dir, &desc, None, Some("secret".into())).is_err()
            );
        }
        assert_eq!(fs::read_dir(dir)?.count(), 0);
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn symlinks_and_insecure_permissions_are_rejected() -> io::Result<()> {
    use std::os::unix::fs::{symlink, PermissionsExt};

    isolated(|dir, desc| {
        let key = credential_path(dir, desc.pid);
        let ready = dir.join("ready.json");
        let data = dir.join("user-file");
        fs::write(&data, "protected")?;
        symlink(&data, &key)?;
        assert!(ControlPublication::publish_in(dir, &desc, None, Some("secret".into())).is_err());
        assert_eq!(fs::read_to_string(&data)?, "protected");
        fs::remove_file(&key)?;
        symlink(&data, &ready)?;
        assert!(
            ControlPublication::publish_in(dir, &desc, Some(&ready), Some("secret".into()))
                .is_err()
        );
        assert_eq!(fs::read_to_string(&data)?, "protected");
        let registration = ControlPublication::publish_in(dir, &desc, None, Some("secret".into()))?;
        assert_eq!(key.metadata()?.permissions().mode() & 0o777, 0o600);
        fs::set_permissions(&key, fs::Permissions::from_mode(0o644))?;
        assert!(credential_in(dir, &desc).is_none());
        fs::set_permissions(&key, fs::Permissions::from_mode(0o600))?;
        drop(registration);
        assert!(!key.exists());
        Ok(())
    })
}

#[test]
fn failing_to_publish_the_launchers_record_retires_the_private_registration() -> io::Result<()> {
    isolated(|dir, desc| {
        let invalid = dir.join("not-a-directory");
        fs::write(&invalid, b"protected")?;
        let path = invalid.join("ready.json");
        assert!(
            ControlPublication::publish_in(dir, &desc, Some(&path), Some("secret".into())).is_err()
        );
        assert_eq!(fs::read_to_string(&invalid)?, "protected");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn competing_publishers_cannot_steal_a_ready_path_during_selection() -> io::Result<()> {
    isolated(|dir, desc| {
        let path = dir.join("chosen.json");
        let held = publication_locks(std::slice::from_ref(&path))?;
        let registry = dir.join("registry");
        let publish =
            || ControlPublication::publish_in(&registry, &desc, Some(&path), Some("token".into()));
        assert!(publish().is_err());
        assert!(!path.exists());
        assert!(!credential_path(&registry, desc.pid).exists());
        drop(held);
        let published = publish()?;
        assert!(load_ready_file(&path).is_some());
        drop(published);
        assert!(!path.exists());
        Ok(())
    })
}

#[test]
fn shutdown_retires_only_original_unchanged_control_files() -> io::Result<()> {
    isolated(|dir, desc| {
        let ready = dir.join("ready.json");
        let target = dir.join(format!("target-{}.json", desc.pid));
        let key = credential_path(dir, desc.pid);
        let register =
            || ControlPublication::publish_in(dir, &desc, Some(&ready), Some("test".into()));
        for path in [&ready, &target, &key] {
            let owner = register()?;
            let bytes = fs::read(path)?;
            write_private_record(path, &bytes)?;
            drop(owner);
            assert!(fs::read(path)? == bytes);
            fs::remove_file(path)?;
            assert_eq!(fs::read_dir(dir)?.count(), 0);

            let owner = register()?;
            let mut edited = fs::read(path)?;
            edited.push(b' ');
            fs::write(path, &edited)?;
            drop(owner);
            assert!(fs::read(path)? == edited);
            fs::remove_file(path)?;
            assert_eq!(fs::read_dir(dir)?.count(), 0);
        }
        let first = register()?;
        let next = register()?;
        drop(first);
        assert!(ready.is_file() && target.is_file() && credential_in(dir, &desc).is_some());
        drop(next);
        assert_eq!(fs::read_dir(dir)?.count(), 0);
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn shutdown_does_not_follow_a_record_into_a_replaced_parent() -> io::Result<()> {
    isolated(|dir, desc| {
        let parent = dir.join("project");
        let ready = parent.join("ready.json");
        let owner = ControlPublication::publish_in(dir, &desc, Some(&ready), None)?;
        let old = dir.join("old");
        fs::rename(&parent, &old)?;
        fs::create_dir(&parent)?;
        fs::rename(old.join("ready.json"), &ready)?;
        drop(owner);
        assert!(ready.is_file());
        assert!(!dir.join(format!("target-{}.json", desc.pid)).exists());
        Ok(())
    })
}
