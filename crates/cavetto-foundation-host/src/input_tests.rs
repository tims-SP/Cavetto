use super::*;
use std::time::Duration;

#[test]
fn unpublished_provider_change_cannot_retarget_a_visible_click() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(2))?;
    let mut app = Workspace::start(
        &mut runtime,
        permissions::dashboard_sources(),
        dir.path().join("workspace"),
    )?;
    app.open_app(BOARD)?;
    app.publish(&mut runtime)?;
    let click = permissions::gesture(&app, "staging-board", Value::Null);
    runtime.dev_eval(
        app.apps[&BOARD].target,
        r#"cavettoEmit(JSON.stringify([["attr",2,"label","replacement"]]));"done""#.into(),
        "replace.js",
    )?;
    let rejected = app.dispatch(&mut runtime, &[click]);
    app.compose_scenes(&runtime)?;
    let current = permissions::gesture(&app, "staging-board", Value::Null);
    app.dispatch(&mut runtime, &[current])?;
    app.close(&mut runtime);
    assert_eq!(rejected.unwrap_err(), "stale input snapshot");
    Ok(())
}

#[test]
fn mounted_board_can_drain_a_new_click_while_shell_is_paused() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut runtime = Runtime::new(dir.path().into(), Duration::from_secs(2))?;
    let mut app = Workspace::start(
        &mut runtime,
        permissions::dashboard_sources(),
        dir.path().join("workspace"),
    )?;
    app.open_app(BOARD)?;
    app.publish(&mut runtime)?;
    let shell = app.shell();
    let debug = runtime.debug_control(shell)?;
    let [mut chrome, mut board] = runtime.message_ports([shell, app.apps[&BOARD].target])?;
    debug.arm_pause()?;
    std::thread::scope(|scope| -> Result<(), String> {
        let pending = scope.spawn(move || chrome.message(&json!({"type":"drain"})));
        let frames = debug.take_pause_frames(Duration::from_secs(5));
        let request = json!({"probe": "board"});
        let click = permissions::gesture(&app, "staging-board", request.clone());
        let reply = app
            .route_input(&[click])
            .and_then(|input| input.dispatch_on(&mut board));
        let held = debug.active_frames();
        debug.disconnect();
        assert!(frames.is_some());
        assert_eq!(held, frames);
        assert_eq!(reply?, request);
        assert_eq!(board.message(&json!({"type":"drain"}))?, Value::Null);
        assert_eq!(pending.join().unwrap()?, Value::Null);
        Ok(())
    })?;
    app.close(&mut runtime);
    Ok(())
}
