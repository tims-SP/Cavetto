    #[test]
    fn verified_or_incomplete_save_without_mounts_never_uses_ordinary_history() -> Result<(), String> {
        let temp = tempfile::tempdir().unwrap();
        let mut runtime = Runtime::new(temp.path().into(), Duration::from_secs(30))?;
        let mut app = Workspace::start(&mut runtime, dashboard_sources(), temp.path().join("home"))?;
        app.set_desktop_context(&mut runtime, DesktopContext {
            platform: "linux".into(),
            provider_access_available: true,
            ..DesktopContext::default()
        })?;
        let board = app.apps[&BOARD].subject.clone();
        let files = app.apps[&FILES].subject.clone();
        assert!(app.signed_save.is_none());
        assert!(app.register_pending_save(&runtime, &board, &files)?.is_none());
        for obstruct in [false, true] {
            app.open_section(Section::Apps)?;
            app.publish(&mut runtime)?;
            for action in ["revoke", "allow"] {
                let request = press(&mut app, &mut runtime, action)?;
                app.apply_provider_access(&mut runtime, request)?;
            }
            let confirm = press(&mut app, &mut runtime, "confirm")?;
            if obstruct {
                let origin = Policy::path(&app.core).with_file_name("provider-approval-origin-v1.bin");
                fs::remove_file(&origin).unwrap();
                fs::create_dir(&origin).unwrap();
            }
            app.confirm_save_with_live_subjects(&mut runtime, confirm, |a, b| {
                assert_eq!((a, b), (&board, &files));
                Ok(())
            })?;
            assert_eq!(app.access.requires_save_registration(), (!obstruct).then_some(true));
            assert!(app.provider_allowed(Link::Save));
            app.open_section(Section::Home)?;
            let id = app.articles[0].id.clone();
            app.apply(&mut runtime, READER, Action::Collect { id: id.clone() })?;
            app.apply(&mut runtime, BOARD, Action::SaveAs { id })?;
            assert!(app.picker.is_some());
            app.apply(&mut runtime, FILES, Action::Documents)?;
            assert!(
                matches!(app.receipt, Some(crate::Receipt::Failed { .. })),
                "a live approval without signed mounts must not publish an ordinary save"
            );
            assert!(app.picker.is_none() && !app.saving());
            assert!(app.core.tasks().history(&files)?.is_empty());
            assert!(!app.root.join("Documents").exists() || fs::read_dir(app.root.join("Documents")).unwrap().next().is_none());
        }
        app.close(&mut runtime);
        Ok(())
    }
