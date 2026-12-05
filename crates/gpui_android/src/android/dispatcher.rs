use android_activity::AndroidAppWaker;
use gpui::{
    PlatformDispatcher, Priority, PriorityQueueReceiver, PriorityQueueSender, RunnableVariant,
    profiler,
};
use parking_lot::{Condvar, Mutex};
use std::collections::BinaryHeap;
use std::cmp::Reverse;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

struct TimerEntry {
    deadline: Instant,
    seq: u64,
    runnable: RunnableVariant,
}

impl PartialEq for TimerEntry {
    fn eq(&self, other: &Self) -> bool {
        self.deadline == other.deadline && self.seq == other.seq
    }
}
impl Eq for TimerEntry {}
impl PartialOrd for TimerEntry {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for TimerEntry {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.deadline
            .cmp(&other.deadline)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

pub struct AndroidDispatcher {
    main_sender: PriorityQueueSender<RunnableVariant>,
    main_receiver: PriorityQueueReceiver<RunnableVariant>,
    waker: AndroidAppWaker,
    background_sender: PriorityQueueSender<RunnableVariant>,
    _background_threads: Vec<thread::JoinHandle<()>>,
    timers: Arc<(Mutex<(BinaryHeap<Reverse<TimerEntry>>, u64, bool)>, Condvar)>,
    main_thread_id: thread::ThreadId,
}

impl AndroidDispatcher {
    pub fn new(waker: AndroidAppWaker) -> Self {
        let (main_sender, main_receiver) = PriorityQueueReceiver::new();
        let (background_sender, background_receiver) = PriorityQueueReceiver::new();

        let thread_count = std::thread::available_parallelism()
            .map_or(2, |n| n.get().clamp(2, 4));
        let mut background_threads = (0..thread_count)
            .map(|i| {
                let receiver = background_receiver.clone();
                thread::Builder::new()
                    .name(format!("gpui-android-worker-{i}"))
                    .spawn(move || {
                        for runnable in receiver.iter() {
                            let location = runnable.metadata().location;
                            let spawned = runnable.metadata().spawned;
                            profiler::update_running_task(spawned, location);
                            runnable.run();
                            profiler::save_task_timing();
                        }
                    })
                    .expect("spawn android worker thread")
            })
            .collect::<Vec<_>>();

        let timers = Arc::new((Mutex::new((BinaryHeap::new(), 0u64, false)), Condvar::new()));
        let timers_bg = Arc::clone(&timers);
        let timer_thread = thread::Builder::new()
            .name("gpui-android-timer".to_string())
            .spawn(move || {
                let (lock, cv) = &*timers_bg;
                loop {
                    let next_ready = {
                        let mut guard = lock.lock();
                        if guard.2 {
                            break;
                        }
                        let now = Instant::now();
                        if let Some(Reverse(top)) = guard.0.peek() {
                            if top.deadline <= now {
                                Some(guard.0.pop().unwrap().0.runnable)
                            } else {
                                let wait_dur = top.deadline.saturating_duration_since(now);
                                cv.wait_for(&mut guard, wait_dur);
                                None
                            }
                        } else {
                            cv.wait(&mut guard);
                            None
                        }
                    };
                    if let Some(runnable) = next_ready {
                        let location = runnable.metadata().location;
                        let spawned = runnable.metadata().spawned;
                        profiler::update_running_task(spawned, location);
                        runnable.run();
                        profiler::save_task_timing();
                    }
                }
            })
            .expect("spawn android timer thread");
        background_threads.push(timer_thread);

        Self {
            main_sender,
            main_receiver,
            waker,
            background_sender,
            _background_threads: background_threads,
            timers,
            main_thread_id: thread::current().id(),
        }
    }

    pub fn drain_main_thread(&self) {
        while let Ok(runnable) = self.main_receiver.try_recv() {
            let location = runnable.metadata().location;
            let spawned = runnable.metadata().spawned;
            profiler::update_running_task(spawned, location);
            runnable.run();
            profiler::save_task_timing();
        }
    }
}

impl Drop for AndroidDispatcher {
    fn drop(&mut self) {
        let (lock, cv) = &*self.timers;
        lock.lock().2 = true;
        cv.notify_all();
    }
}

impl PlatformDispatcher for AndroidDispatcher {
    fn is_main_thread(&self) -> bool {
        thread::current().id() == self.main_thread_id
    }

    fn dispatch(&self, runnable: RunnableVariant, priority: Priority) {
        let _ = self.background_sender.send(priority, runnable);
    }

    fn dispatch_on_main_thread(&self, runnable: RunnableVariant, priority: Priority) {
        if let Err(err) = self.main_sender.send(priority, runnable) {
            std::mem::forget(err);
            return;
        }
        self.waker.wake();
    }

    fn dispatch_after(&self, duration: Duration, runnable: RunnableVariant) {
        let (lock, cv) = &*self.timers;
        let mut guard = lock.lock();
        let seq = guard.1;
        guard.1 = seq.wrapping_add(1);
        guard.0.push(Reverse(TimerEntry {
            deadline: Instant::now() + duration,
            seq,
            runnable,
        }));
        cv.notify_all();
    }

    fn spawn_realtime(&self, f: Box<dyn FnOnce() + Send>) {
        thread::spawn(f);
    }
}
