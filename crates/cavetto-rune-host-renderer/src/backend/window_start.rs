//! One receipt per native window start, bound before registering the view.
use std::sync::Mutex;

pub(crate) struct WindowStart<T>(Mutex<Option<T>>);

impl<T> WindowStart<T> {
    pub(crate) fn new(observer: T) -> Self {
        Self(Mutex::new(Some(observer)))
    }

    pub(crate) fn finish(&self, notify: impl FnOnce(T)) {
        // Remove the observer before calling out. Keep no result to replay.
        let observer = self
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        if let Some(observer) = observer {
            notify(observer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::WindowStart;
    use std::sync::mpsc;

    #[test]
    fn late_old_view_result_stays_with_its_original_registration() {
        let (old_sink, old_result) = mpsc::channel();
        let old_view = WindowStart::new(old_sink);
        let (new_sink, new_result) = mpsc::channel();
        let new_view = WindowStart::new(new_sink);

        old_view.finish(|sink| sink.send("old first frame").unwrap());
        assert_eq!(old_result.try_recv(), Ok("old first frame"));
        assert_eq!(new_result.try_recv(), Err(mpsc::TryRecvError::Empty));

        old_view.finish(|_| panic!("old error must not be replayed"));
        new_view.finish(|sink| sink.send("new first frame").unwrap());
        assert_eq!(new_result.try_recv(), Ok("new first frame"));
    }

    #[test]
    fn failure_consumes_only_its_observer_even_with_a_late_first_frame() {
        let (old_sink, old_result) = mpsc::channel();
        let old_view = WindowStart::new(old_sink);
        let (sink, result) = mpsc::channel();
        let candidate = WindowStart::new(sink);

        candidate.finish(|sink| {
            candidate.finish(|_| panic!("failure must remove its observer before calling out"));
            sink.send("startup failed").unwrap();
        });
        candidate.finish(|_| panic!("late first frame must not report success"));

        assert_eq!(result.try_recv(), Ok("startup failed"));
        assert_eq!(result.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert_eq!(old_result.try_recv(), Err(mpsc::TryRecvError::Empty));
        old_view.finish(|sink| sink.send("old first frame").unwrap());
        assert_eq!(old_result.try_recv(), Ok("old first frame"));
    }

    #[test]
    fn competing_first_frame_and_failure_report_once() {
        let (sink, result) = mpsc::channel();
        let view = WindowStart::new(sink);
        std::thread::scope(|scope| {
            scope.spawn(|| view.finish(|sink| sink.send("first frame").unwrap()));
            scope.spawn(|| view.finish(|sink| sink.send("startup failed").unwrap()));
        });
        assert!(matches!(
            result.try_recv(),
            Ok("first frame" | "startup failed")
        ));
        assert_eq!(result.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
