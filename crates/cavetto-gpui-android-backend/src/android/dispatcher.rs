use android_activity::AndroidAppWaker;
use gpui::{PlatformDispatcher, Priority, RunnableVariant, profiler};
use parking_lot::{Condvar, Mutex};
use std::collections::{BinaryHeap, VecDeque};
use std::cmp::Reverse;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

struct PriorityBuckets<T> {
    high: VecDeque<T>,
    medium: VecDeque<T>,
    low: VecDeque<T>,
    closed: bool,
}

impl<T> PriorityBuckets<T> {
    fn new() -> Self {
        Self {
            high: VecDeque::new(),
            medium: VecDeque::new(),
            low: VecDeque::new(),
            closed: false,
        }
    }

    fn pop(&mut self) -> Option<T> {
        self.high
            .pop_front()
            .or_else(|| self.medium.pop_front())
            .or_else(|| self.low.pop_front())
    }
}

struct PriorityQueueState<T> {
    buckets: Mutex<PriorityBuckets<T>>,
    cv: Condvar,
}

struct AndroidQueueSender<T>(Arc<PriorityQueueState<T>>);

struct AndroidQueueReceiver<T>(Arc<PriorityQueueState<T>>);

impl<T> Clone for AndroidQueueSender<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Clone for AndroidQueueReceiver<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

fn priority_channel<T>() -> (AndroidQueueSender<T>, AndroidQueueReceiver<T>) {
    let state = Arc::new(PriorityQueueState {
        buckets: Mutex::new(PriorityBuckets::new()),
        cv: Condvar::new(),
    });
    (AndroidQueueSender(Arc::clone(&state)), AndroidQueueReceiver(state))
}

impl<T> AndroidQueueSender<T> {
    fn send(&self, priority: Priority, item: T) -> Result<(), T> {
        let mut guard = self.0.buckets.lock();
        if guard.closed {
            return Err(item);
        }
        match priority {
            Priority::RealtimeAudio | Priority::High => guard.high.push_back(item),
            Priority::Medium => guard.medium.push_back(item),
            Priority::Low => guard.low.push_back(item),
        }
        self.0.cv.notify_one();
        Ok(())
    }

    fn close(&self) {
        self.0.buckets.lock().closed = true;
        self.0.cv.notify_all();
    }
}

impl<T> AndroidQueueReceiver<T> {
    fn try_recv(&self) -> Option<T> {
        self.0.buckets.lock().pop()
    }

    fn recv(&self) -> Option<T> {
        let mut guard = self.0.buckets.lock();
        loop {
            if let Some(item) = guard.pop() {
                return Some(item);
            }
            if guard.closed {
                return None;
            }
            self.0.cv.wait(&mut guard);
        }
    }
}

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
    main_sender: AndroidQueueSender<RunnableVariant>,
    main_receiver: AndroidQueueReceiver<RunnableVariant>,
    waker: AndroidAppWaker,
    background_sender: AndroidQueueSender<RunnableVariant>,
    _background_threads: Vec<thread::JoinHandle<()>>,
    timers: Arc<(Mutex<(BinaryHeap<Reverse<TimerEntry>>, u64, bool)>, Condvar)>,
    main_thread_id: thread::ThreadId,
}

impl AndroidDispatcher {
    pub fn new(waker: AndroidAppWaker) -> Self {
        let (main_sender, main_receiver) = priority_channel::<RunnableVariant>();
        let (background_sender, background_receiver) = priority_channel::<RunnableVariant>();

        let thread_count = std::thread::available_parallelism()
            .map_or(2, |n| n.get().clamp(2, 4));
        let mut background_threads = (0..thread_count)
            .map(|i| {
                let receiver = background_receiver.clone();
                thread::Builder::new()
                    .name(format!("cavetto-android-worker-{i}"))
                    .spawn(move || {
                        while let Some(runnable) = receiver.recv() {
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

        let timers = Arc::new((
            Mutex::new((BinaryHeap::<Reverse<TimerEntry>>::new(), 0u64, false)),
            Condvar::new(),
        ));
        let timers_bg = Arc::clone(&timers);
        let timer_thread = thread::Builder::new()
            .name("cavetto-android-timer".to_string())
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
        while let Some(runnable) = self.main_receiver.try_recv() {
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
        self.main_sender.close();
        self.background_sender.close();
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
