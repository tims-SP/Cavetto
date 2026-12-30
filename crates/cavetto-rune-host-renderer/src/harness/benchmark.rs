//! Spec: docs/specs/devtools-and-ci-runbook.md (CON-BENCHMARK-MATRIX).
//! Drive a native Rune window once per publication. Observe only completed
//! draws, without treating them as compositor presentation or a GPU fence.
use crate::{frame_drawn, view, RuneView};
use cavetto_scene_mutation::{
    contract::HostEvent,
    ui_backend::{publish_ui_host_state, UiEventSink, UiHostState},
    Scene,
};
use parking_lot::{Condvar, Mutex};
use rune::AppSpec;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc,
    },
    time::Instant,
};

const GENERATION: u64 = 1;

thread_local! {
    // Rune builds a view and reports the resulting draw on the window thread.
    static TREE: Cell<Option<(Instant, Instant)>> = const { Cell::new(None) };
}

fn timed_view(state: &RuneView, cx: &mut rune::Cx<RuneView>) -> rune::El {
    let start = Instant::now();
    let element = view(state, cx);
    TREE.set(Some((start, Instant::now())));
    element
}

/// A physical event delivered by the window, with its original scene.
pub struct Input {
    pub received: Instant,
    pub origin: Scene,
    pub event: HostEvent,
}

#[derive(Default)]
struct Events(Mutex<Vec<Input>>);

impl UiEventSink for Events {
    fn dispatch_native_events(
        &self,
        generation: u64,
        origin: &Scene,
        events: Vec<HostEvent>,
    ) -> Result<(), String> {
        let received = Instant::now();
        if generation != GENERATION {
            return Err("retired benchmark event".into());
        }
        self.0.lock().extend(events.into_iter().map(|event| Input {
            received,
            origin: origin.clone(),
            event,
        }));
        Ok(())
    }

    fn dispatch_events(
        &self,
        _: u64,
        _: Vec<HostEvent>,
        _: Option<Sender<Result<(), String>>>,
    ) -> Result<(), String> {
        Err("benchmark only accepts native events".into())
    }
}

/// Borrow live observations only during the completed frame callback.
pub struct Draw<'a> {
    pub host: &'a UiHostState,
    pub view: &'a RuneView,
    pub tree_started: Instant,
    pub tree_finished: Instant,
    pub drawn: Instant,
    pub inputs: Vec<Input>,
}

/// Each callback returns the scene for the next frame or `None` to finish.
/// Extra draws caused by platform input are never counted as new publications.
///
/// # Errors
/// Propagates workload, rendering and premature window closure errors.
pub fn run_window(
    title: &str,
    size: (f32, f32),
    initial: Scene,
    mut next: impl FnMut(Draw<'_>) -> Result<Option<Scene>, String> + 'static,
) -> Result<(), String> {
    // Rune's normal desktop quit uses _exit(0), which would hide a workload
    // failure stored below as well as skip the benchmark's resource teardown.
    rune::orderly_exit();
    let shared = Arc::new((Mutex::new(UiHostState::default()), Condvar::new()));
    publish_ui_host_state(&shared, &initial, GENERATION, |_| {});
    let events = Arc::new(Events::default());
    let state = RuneView::new(shared.clone(), events.clone());
    let mut options = AppSpec::without_init(title.to_string(), size, timed_view);
    options.setup = Some(RuneView::setup);
    let app = state.application(options).args([]);
    let window = app.handle();
    let result = Rc::new(RefCell::new(None));
    let finished = result.clone();
    let awaiting = Arc::new(AtomicBool::new(true));
    TREE.set(None);
    let app = app.on_frame_drawn(move |runtime| {
        let drawn = Instant::now();
        frame_drawn(runtime);
        // The compositor can present a base while requesting a rebuild.
        // Keep the publication pending until its actual draw.
        if runtime.state.rendered.get() != crate::DrawState::Presented {
            return;
        }
        let Some((tree_started, tree_finished)) = TREE.take() else {
            return;
        };
        if !awaiting.swap(false, Ordering::AcqRel) {
            return;
        }
        let step = {
            let host = shared.0.lock();
            if host.painted_generation != GENERATION
                || host.painted_bounds.is_empty()
                || !host
                    .painted_scene
                    .as_ref()
                    .is_some_and(|scene| scene.same_snapshot(&host.scene))
                || host.failed_dispatches != 0
            {
                Err(format!(
                    "missing layout, stale paint or rejected event at frame {}",
                    host.frame_seq
                ))
            } else {
                let inputs = std::mem::take(&mut *events.0.lock());
                next(Draw {
                    host: &host,
                    view: &runtime.state,
                    tree_started,
                    tree_finished,
                    drawn,
                    inputs,
                })
            }
        };
        match step {
            Ok(Some(scene)) => {
                let shared = shared.clone();
                let awaiting = awaiting.clone();
                window.update_if(move |state, tx| {
                    publish_ui_host_state(&shared, &scene, GENERATION, |_| {});
                    tx.instant();
                    awaiting.store(true, Ordering::Release);
                    state.refresh_with_focus(true, tx)
                });
            }
            outcome => {
                *finished.borrow_mut() = Some(outcome.map(|_| ()));
                window.close();
            }
        }
    });
    app.try_run()?;
    result
        .take()
        .unwrap_or_else(|| Err("benchmark closed before completion".into()))
}
