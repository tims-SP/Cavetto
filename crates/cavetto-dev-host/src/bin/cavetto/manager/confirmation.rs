//! One-shot confirmations owned by a single trusted native window.
//! The reviewed value stays in the host. Control events carry only the ID.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ReviewId(u64);

#[derive(Default)]
pub(super) struct ReviewIds(u64);

pub(super) struct Confirmation<T> {
    id: ReviewId,
    reviewed: T,
}

impl ReviewIds {
    pub(super) fn issue<T>(&mut self, reviewed: T) -> Option<Confirmation<T>> {
        self.0 = self.0.checked_add(1)?;
        Some(Confirmation {
            id: ReviewId(self.0),
            reviewed,
        })
    }
}

impl<T> Confirmation<T> {
    pub(super) fn id(&self) -> ReviewId {
        self.id
    }

    pub(super) fn reviewed(&self) -> &T {
        &self.reviewed
    }

    /// A stale response must leave the current review intact. Consume a
    /// matching review before handing the value to the effectful caller.
    pub(super) fn take_current(slot: &mut Option<Self>, id: ReviewId) -> Option<T> {
        if slot.as_ref()?.id != id {
            return None;
        }
        slot.take().map(|review| review.reviewed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_current_review_id_can_consume_its_exact_value() {
        let mut ids = ReviewIds::default();
        let first = ids.issue(("installation-a", "resource-a")).unwrap();
        let first_id = first.id();
        let mut pending = Some(first);
        assert_eq!(
            Confirmation::take_current(&mut pending, first_id),
            Some(("installation-a", "resource-a"))
        );
        assert_eq!(Confirmation::take_current(&mut pending, first_id), None);
    }

    #[test]
    fn a_cancelled_review_cannot_consume_its_replacement() {
        let mut ids = ReviewIds::default();
        let mut pending = ids.issue(("installation-a", "resource-a"));
        let old = pending.as_ref().unwrap().id();
        assert!(Confirmation::take_current(&mut pending, old).is_some());

        pending = ids.issue(("installation-a", "resource-b"));
        let new = pending.as_ref().unwrap().id();
        assert_eq!(Confirmation::take_current(&mut pending, old), None);
        assert_eq!(
            pending.as_ref().unwrap().reviewed(),
            &("installation-a", "resource-b")
        );
        assert_eq!(
            Confirmation::take_current(&mut pending, new),
            Some(("installation-a", "resource-b"))
        );
    }

    #[test]
    fn exhaustion_never_reissues_an_old_review_id() {
        let mut ids = ReviewIds(u64::MAX);
        assert!(ids.issue("resource").is_none());
    }
}
