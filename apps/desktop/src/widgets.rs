//! A placement subscribes to a provider's own UI and, independently, to one
//! optional count. Neither the placement nor Home owns the running application.
use crate::{
    files::Files,
    library::{button, row, MUTED},
    news::News,
};
use gpui::{
    div, prelude::*, rgb, App, Context, Entity, EventEmitter, Subscription, WeakEntity, Window,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Provider {
    News,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Summary {
    pub provider: Provider,
    /// None invalidates any previously delivered count, including zero.
    pub count: Option<usize>,
}

// Only the app-owned button may create this authorization. It is local to
// this placement and cannot be serialized or supplied by an imported layout.
pub(crate) struct CountGrant(());

#[derive(Default)]
struct Projection {
    grant: Option<CountGrant>,
    last: Option<usize>,
}

impl Projection {
    fn emit(&mut self, provider: Provider, next: Option<usize>) -> Option<Summary> {
        if next == self.last || (next.is_some() && self.grant.is_none()) {
            return None;
        }
        self.last = next;
        Some(Summary {
            provider,
            count: next,
        })
    }
}

enum Source {
    News(WeakEntity<News>),
    Files(WeakEntity<Files>),
}

impl Source {
    fn provider(&self) -> Provider {
        match self {
            Self::News(_) => Provider::News,
            Self::Files(_) => Provider::Files,
        }
    }

    fn panel(&self, cx: &App) -> Option<gpui::AnyElement> {
        match self {
            Self::News(news) => Some(news.upgrade()?.read(cx).widget_panel().into_any_element()),
            Self::Files(files) => Some(files.upgrade()?.read(cx).widget_panel().into_any_element()),
        }
    }

    fn count(&self, grant: &CountGrant, cx: &App) -> Option<usize> {
        match self {
            Self::News(news) => Some(news.upgrade()?.read(cx).widget_count(grant)),
            Self::Files(files) => Some(files.upgrade()?.read(cx).widget_count(grant)),
        }
    }

    fn observe(
        &self,
        cx: &mut Context<Widget>,
        callback: fn(&mut Widget, &mut Context<Widget>),
    ) -> Option<Subscription> {
        match self {
            Self::News(news) => {
                Some(cx.observe(&news.upgrade()?, move |widget, _, cx| callback(widget, cx)))
            }
            Self::Files(files) => {
                Some(cx.observe(&files.upgrade()?, move |widget, _, cx| callback(widget, cx)))
            }
        }
    }
}

pub struct Widget {
    source: Source,
    visible: bool,
    release: Option<Subscription>,
    render_updates: Option<Subscription>,
    count_updates: Option<Subscription>,
    projection: Projection,
}

impl EventEmitter<Provider> for Widget {}
impl EventEmitter<Summary> for Widget {}

impl Widget {
    pub fn news(app: &Entity<News>, cx: &mut App) -> Entity<Self> {
        Self::new(app, Source::News(app.downgrade()), cx)
    }
    pub fn files(app: &Entity<Files>, cx: &mut App) -> Entity<Self> {
        Self::new(app, Source::Files(app.downgrade()), cx)
    }
    fn new<T: 'static>(app: &Entity<T>, source: Source, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let release = cx.observe_release(app, |widget, _, cx| widget.unmount(cx));
            let render_updates = source.observe(cx, Self::redraw);
            Self {
                source,
                visible: true,
                release: Some(release),
                render_updates,
                count_updates: None,
                projection: Projection::default(),
            }
        })
    }

    pub fn live(&self) -> bool {
        self.release.is_some()
            && match &self.source {
                Source::News(entity) => entity.upgrade().is_some(),
                Source::Files(entity) => entity.upgrade().is_some(),
            }
    }

    fn redraw(&mut self, cx: &mut Context<Self>) {
        if self.visible && self.live() {
            cx.notify();
        }
    }

    fn deliver(&mut self, cx: &mut Context<Self>) {
        let next = if self.visible && self.live() && self.count_updates.is_some() {
            self.projection
                .grant
                .as_ref()
                .and_then(|grant| self.source.count(grant, cx))
        } else {
            None
        };
        if let Some(message) = self.projection.emit(self.source.provider(), next) {
            cx.emit(message);
        }
    }

    fn subscribe(&mut self, cx: &mut Context<Self>) {
        self.count_updates = if self.visible && self.live() && self.projection.grant.is_some() {
            self.source.observe(cx, Self::deliver)
        } else {
            None
        };
        self.deliver(cx);
    }

    fn consent(&mut self, cx: &mut Context<Self>) {
        if !self.visible || !self.live() {
            return;
        }
        self.projection.grant = if self.projection.grant.is_some() {
            None
        } else {
            Some(CountGrant(()))
        };
        self.subscribe(cx);
        cx.notify();
    }

    pub fn visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if !self.live() || self.visible == visible {
            return;
        }
        self.visible = visible;
        self.render_updates = if visible {
            self.source.observe(cx, Self::redraw)
        } else {
            None
        };
        self.subscribe(cx);
        cx.notify();
    }

    /// An expired placement can never bind a new generation by provider name.
    pub fn unmount(&mut self, cx: &mut Context<Self>) {
        if self.release.take().is_none() {
            return;
        }
        self.visible = false;
        self.render_updates = None;
        self.projection.grant = None;
        self.subscribe(cx);
        cx.notify();
    }
}

impl Render for Widget {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = div().size_full().flex().flex_col().gap_1().min_w_0();
        if !self.live() {
            return body.child("Provider closed");
        }
        if !self.visible {
            return body;
        }
        let Some(panel) = self.source.panel(cx) else {
            return body.child("Provider unavailable");
        };
        let action = if self.projection.grant.is_some() {
            "Revoke count"
        } else {
            "Share count"
        };
        body.child(
            div()
                .id("items")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .text_sm()
                .text_color(rgb(MUTED))
                .child(panel),
        )
        .child(
            row()
                .flex_shrink_0()
                .child(button("open", "Open", cx, |widget, cx| {
                    if widget.visible && widget.live() {
                        cx.emit(widget.source.provider());
                    }
                }))
                .child(button("consent", action, cx, Self::consent)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projections_are_per_placement_and_revocation_stops_late_delivery() {
        let mut a = Projection::default();
        let mut b = Projection::default();
        assert_eq!(a.emit(Provider::News, Some(12)), None);
        a.grant = Some(CountGrant(()));
        assert_eq!(a.emit(Provider::News, Some(12)).unwrap().count, Some(12));
        assert_eq!(a.emit(Provider::News, Some(12)), None);
        assert!(b.emit(Provider::News, Some(12)).is_none());
        assert_eq!(a.emit(Provider::News, Some(0)).unwrap().count, Some(0));
        a.grant = None;
        assert_eq!(a.emit(Provider::News, None).unwrap().count, None);
        assert!(a.emit(Provider::News, Some(3)).is_none());
        assert!(a.emit(Provider::News, None).is_none());
    }
}
