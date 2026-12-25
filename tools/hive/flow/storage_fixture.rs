    #[test]
    fn conditional_writers_cannot_both_replace_the_same_snapshot() {
        use std::{sync::Barrier, thread};

        let dir = tempfile::tempdir().unwrap();
        let write = |args: Value| kv_app_storage(dir.path(), "set", &args);
        write(json!({"key":"neighbor","value":[1,2]})).unwrap();
        write(json!({"key":"view","value":"base"})).unwrap();
        let replace = |value: &str| write(json!({"key":"view","expected":"base","value":value}));
        let path = dir.path().join("kv.json");

        // A second source instance can see either a busy lock or a newer value.
        let start = Barrier::new(2);
        let attempt = |value: &str| {
            start.wait();
            replace(value)
        };
        let (left, right) = thread::scope(|scope| {
            let first = scope.spawn(|| attempt("left"));
            let second = scope.spawn(|| attempt("right"));
            (first.join().unwrap(), second.join().unwrap())
        });
        let (winner, loser, error) = match (left, right) {
            (Ok(_), Err(error)) => ("left", "right", error),
            (Err(error), Ok(_)) => ("right", "left", error),
            other => panic!("expected one successful publication, got {other:?}"),
        };
        let stale = "Saved value changed. Reopen it and retry.";
        assert!(error == STORAGE_FAILURE || error == stale);
        let published = std::fs::read(&path).unwrap();
        let saved: Value = serde_json::from_slice(&published).unwrap();
        assert_eq!(saved, json!({"view":winner,"neighbor":[1,2]}));

        // Once both descriptors have closed the old snapshot is still stale.
        assert_eq!(replace(loser).unwrap_err(), stale);
        assert_eq!(std::fs::read(&path).unwrap(), published);
        write(json!({"key":"view","expected":winner,"value":"current"})).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved, json!({"view":"current","neighbor":[1,2]}));
    }
