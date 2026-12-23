use super::*;

pub(super) struct Pump<'a> {
    pub rx: &'a js_queue::Commands,
    pub sync: bool,
    pub next: Result<Option<JsCmd>, ()>,
}

impl Pump<'_> {
    pub fn run(
        &mut self,
        workspace: &mut Workspace,
        provider: &mut cavetto_spidermonkey::MessagePort<'_>,
        done: &dyn Fn() -> bool,
        debug: cavetto_spidermonkey::DebugControl,
        current: u64,
        shared: &Arc<(Mutex<SharedHostState>, Condvar)>,
        wake: &async_channel::Sender<()>,
        observer: Option<&cavetto_runtime::HostInputObserver>,
    ) {
        let rx = self.rx;
        self.next = (|| {
            let interval = Duration::from_millis(8);
            let mut last_click = None;
            while !done() {
                if !debug.is_paused() {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let command = match rx.recv_timeout(interval) {
                    Ok(cmd) => cmd,
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        debug.shutdown();
                        return Err(());
                    }
                };
                // An interrupt can stop the running Shell before its queued
                // checkpoint. Defer that notification until both ports return.
                // All other commands retain their usual ordering barriers.
                if matches!(command, JsCmd::DebugSync) && debug.is_paused() && !self.sync {
                    self.sync = true;
                    continue;
                }
                if rx.is_closed() || !debug.is_paused() {
                    return Ok(Some(command));
                }
                // Keep a live invoke in FIFO order for the regular owner.
                // Parking it outside the pump would block provider input even
                // after its caller has cancelled the unadmitted request.
                if let JsCmd::FrameworkInvoke(request) = &command {
                    while request.pending() {
                        if done() || !debug.is_paused() || rx.is_closed() {
                            return Ok(Some(command));
                        }
                        std::thread::sleep(interval);
                    }
                    js_queue::cancel(command, crate::UiInputPermit::EXPIRED);
                    continue;
                }
                // Preparing a reload requires both borrowed ports back. Parking
                // it here would stop provider input even after the caller times
                // out. Reject before preparation and leave the stop intact.
                if matches!(command, JsCmd::HotReload { .. }) {
                    js_queue::cancel(
                        command,
                        "resume or detach the paused Shell before reloading",
                    );
                    continue;
                }
                let start = Instant::now();
                let live = || !rx.is_closed();
                let mut edit;
                let (event, result) = match &command {
                    JsCmd::DispatchEvents {
                        generation,
                        events,
                        native: true,
                        reply: None,
                        ..
                    } if *generation == current && events.len() == 1 => {
                        let click = &events[0];
                        let scene = workspace.scene();
                        {
                            let mut state = shared.0.lock();
                            // A repeat can carry the newly published revision
                            // before the window has painted it. Never park it
                            // until detach or replay it on a different frame.
                            if last_click == Some(click.target_node_id)
                                && click.event_type == "click"
                                && click.phase == EventPhase::Target
                                && click.point.is_some()
                                && (click.scene_revision < scene.revision()
                                    || state.painted_scene_rev < scene.revision())
                            {
                                state.stale_dispatches += 1;
                                continue;
                            }
                            if !crate::desktop::matches_visible_click(
                                &state, scene, current, events,
                            ) {
                                return Ok(Some(command));
                            }
                        }
                        (
                            &events[0],
                            workspace.paused_provider_click(provider, events, live),
                        )
                    }
                    JsCmd::NativeEdit {
                        generation,
                        origin,
                        events,
                    } if *generation == current
                        && events.len() == 1
                        && events[0].event_type == "input" =>
                    {
                        // Keep the queued command intact if this field is a barrier.
                        edit = events[0].clone();
                        let scene = workspace.scene();
                        if edit.phase != EventPhase::Target
                            || !scene.same_input_binding(origin, edit.target_node_id)
                            || !scene.accept_local_edit(origin, std::slice::from_mut(&mut edit))
                        {
                            return Ok(Some(command));
                        }
                        (&edit, workspace.paused_title_filter(provider, &edit, live))
                    }
                    _ => return Ok(Some(command)),
                };
                match result {
                    Ok(false) => return Ok(Some(command)),
                    Err(error) => {
                        let mut state = shared.0.lock();
                        state.failed_publishes += 1;
                        state.last_publish_error = Some(error);
                        continue;
                    }
                    Ok(true) => {}
                }

                last_click = (event.event_type == "click").then_some(event.target_node_id);
                if let Some(observer) = observer {
                    if let Err(error) = observer.dispatched(current, event) {
                        shared.0.lock().last_publish_error =
                            Some(format!("input evidence: {error}"));
                    }
                }
                super::super::publish(shared, workspace.scene(), current, |state| {
                    workspace.bind_video(state);
                    state.time_dispatch(start, start.elapsed().as_micros() as u64);
                });
                let _ = wake.try_send(());
            }
            Ok(None)
        })();
    }
}

impl App {
    // None means no checkpoint was sent. Breakpoint installation and
    // unsupported workspaces keep the regular synchronous path.
    pub(super) fn pump_pause(&mut self, pump: &mut Pump<'_>) -> Option<()> {
        let debug = self.core.debug_control(self.target).ok()?;
        let ws = self.workspace.as_mut()?;
        if pump.rx.is_closed() || !debug.pause_requested() || self.target != ws.shell() {
            return None;
        }
        let [mut shell, mut provider] = self
            .core
            .message_ports([self.target, ws.pause_provider()?])
            .ok()?;
        std::thread::scope(|scope| {
            let checkpoint = scope.spawn(move || shell.debug_sync());
            pump.run(
                ws,
                &mut provider,
                &|| checkpoint.is_finished(),
                debug,
                self.generation,
                &self.shared,
                &self.wake,
                self.input_observer.as_ref(),
            );
        });
        Some(())
    }
}
