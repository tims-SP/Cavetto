//! A subscription is an explicit local library entry or a public HTTPS endpoint.
//! The cache and reading activity remain usable independently of a refresh.
use crate::{
    input::{Input, Submit},
    library::{button, err, row, Library, MINT, MUTED, PANEL},
    Share,
};
use cavetto_host_feeds::{
    parse, public_url, BusinessState, Cache, CachedState, Channel, Import, Story, LIMIT,
    MAX_SOURCES, SAMPLE,
};
use gpui::{div, prelude::*, px, rgb, uniform_list, App, Context, Entity, EventEmitter, Window};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    time::Duration,
};

const STORE: &str = "subscriptions.json";
const CACHE_STORE: &str = "feed-cache.json";

fn fetch(lib: &Library, source: &str) -> Result<Channel, String> {
    let bytes = if source == SAMPLE {
        include_bytes!("../../../apps/foundation/feed.xml").to_vec()
    } else if source.starts_with("https://") {
        let url = url::Url::parse(source).map_err(err)?;
        let client = cavetto_host_video::public_client(&url, Duration::from_secs(12))?;
        let response = client.get(url).send().map_err(|e| err(e.without_url()))?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status()));
        }
        let mut bytes = Vec::new();
        response
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        bytes
    } else {
        lib.read(source, LIMIT as u64)?
    };
    parse(source, &bytes)
}

fn preview_import(lib: &Library, path: &str, cache: &Cache) -> Result<Import, String> {
    if !path.to_ascii_lowercase().ends_with(".opml") {
        return Err("Choose a local .opml file inside your library".into());
    }
    let bytes = lib.read(path, LIMIT as u64)?;
    Import::preview(&bytes, cache)
}

fn load_cache(lib: &Library) -> Result<Cache, String> {
    let business: BusinessState = lib.load(STORE)?;
    let cached: CachedState = lib.load_cache(CACHE_STORE)?;
    Ok(Cache::from_parts(business, cached))
}

fn store_cache(lib: &Library, cache: &Cache) -> Result<(), String> {
    let (business, cached) = cache.parts();
    lib.store(STORE, &business)?;
    lib.store_cache(CACHE_STORE, &cached)
}

fn export_cache(lib: &Library, cache: &Cache, name: &str) -> Result<usize, String> {
    let (count, output) = cache.export_opml(name)?;
    let mut file = tempfile::NamedTempFile::new_in(&lib.root).map_err(err)?;
    file.write_all(output.as_bytes()).map_err(err)?;
    file.as_file().sync_all().map_err(err)?;
    file.persist_noclobber(lib.root.join(name)).map_err(err)?;
    Ok(count)
}

pub struct News {
    lib: Library,
    cache: Cache,
    source: Option<String>,
    current: Option<String>,
    saved: bool,
    address: Entity<Input>,
    filter: Entity<Input>,
    status: String,
    busy: bool,
    unread: bool,
    group: Option<String>,
    organize: bool,
    group_input: Entity<Input>,
    opml_input: Entity<Input>,
    pending: Option<Import>,
}
impl EventEmitter<Share> for News {}
impl News {
    pub fn open(lib: Library, cx: &mut App) -> Result<Entity<Self>, String> {
        let mut cache = load_cache(&lib)?;
        if !lib.state.join(STORE).exists() {
            cache.apply(SAMPLE.into(), fetch(&lib, SAMPLE)?)?;
            store_cache(&lib, &cache)?;
        }
        Ok(cx.new(|cx| {
            let address = cx.new(|cx| Input::new("HTTPS feed or library path", cx));
            let filter = cx.new(|cx| Input::new("Search articles", cx));
            cx.subscribe(&address, |this: &mut Self, _input, _: &Submit, cx| {
                this.subscribe(cx)
            })
            .detach();
            cx.observe(&filter, |_, _, cx| cx.notify()).detach();
            let current = cache.last_read.clone();
            let saved = current.as_ref().is_some_and(|id| {
                cache.saved.contains_key(id)
                    && !cache
                        .sources
                        .values()
                        .any(|channel| channel.stories.iter().any(|story| &story.id == id))
            });
            Self {
                lib,
                cache,
                source: None,
                current,
                saved,
                unread: false,
                group: None,
                organize: false,
                group_input: cx.new(|cx| Input::new("Folder or blank to ungroup", cx)),
                opml_input: cx.new(|cx| Input::new("subscriptions.opml", cx)),
                pending: None,
                address,
                filter,
                busy: false,
                status: "Offline library".into(),
            }
        }))
    }
    fn start_import(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        let result = self.cache.import(pending);
        match result {
            Err(e) => self.status = e,
            Ok(sources) => {
                if let Err(e) = store_cache(&self.lib, &self.cache) {
                    for key in sources {
                        self.cache.remove(&key);
                    }
                    self.status = e;
                    return;
                }
                self.refresh(sources, cx);
            }
        }
    }

    fn manage(&self, cx: &Context<Self>) -> impl IntoElement {
        let back = button("back", "Back to articles", cx, |s, _| {
            s.pending = None;
            s.organize = false;
        });
        let mut panel = div()
            .id("manage-feeds")
            .size_full()
            .overflow_y_scroll()
            .bg(rgb(PANEL))
            .p_4()
            .child(
                row()
                    .child(back)
                    .child(div().text_xl().child("Subscriptions")),
            )
            .child(
                div()
                    .mt_3()
                    .text_color(rgb(MINT))
                    .child(self.status.clone()),
            );
        if let Some(pending) = &self.pending {
            let count = pending.entries.len();
            let skipped = pending.skipped;
            let summary = format!("New feeds · {count}     Skipped · {skipped}");
            let consent = "Preview is offline. Only import if you trust every address below.";
            panel = panel
                .child(div().mt_4().child(summary))
                .child(div().text_sm().text_color(rgb(MUTED)).child(consent));
            for (url, (name, folder)) in &pending.entries {
                panel = panel.child(div().mt_3().child(url.clone())).child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(format!("{folder}   {name}")),
                );
            }
            return panel.child(
                row()
                    .mt_4()
                    .child(button(
                        "confirm-opml",
                        "Import & fetch",
                        cx,
                        Self::start_import,
                    ))
                    .child(button("cancel-opml", "Cancel", cx, |s, _| {
                        s.pending = None;
                        s.status = "Import cancelled".into();
                    })),
            );
        }
        if !self.busy {
            let preview = button("preview-opml", "Preview OPML", cx, |s, cx| {
                let name = s.opml_input.read(cx).value();
                match preview_import(&s.lib, name.trim(), &s.cache) {
                    Ok(data) => {
                        s.pending = Some(data);
                        s.status = "Review before subscribing".into();
                    }
                    Err(e) => s.status = e,
                }
            });
            let export = button("export-opml", "Export OPML", cx, |s, cx| {
                let name = s.opml_input.read(cx).value();
                let name = if name.trim().is_empty() {
                    "subscriptions.opml"
                } else {
                    name.trim()
                };
                s.status = match export_cache(&s.lib, &s.cache, name) {
                    Ok(count) => format!("Exported {count} subscriptions to {name}"),
                    Err(e) => e,
                };
            });
            let hint="Use a library .opml file. Export includes HTTPS addresses and query parameters. Keep it private.";
            panel = panel
                .child(
                    row()
                        .mt_4()
                        .child(self.opml_input.clone())
                        .child(preview)
                        .child(export),
                )
                .child(div().mt_2().text_sm().text_color(rgb(MUTED)).child(hint))
                .child(
                    row()
                        .mt_4()
                        .child(self.group_input.clone())
                        .child("Choose Set folder beside a subscription."),
                );
        }
        let groups = self.cache.folders.values().collect::<BTreeSet<_>>();
        let mut filters = row().mt_3();
        for (i, group) in groups.into_iter().enumerate() {
            let group = group.clone();
            filters = filters.child(button(
                ("folder", i),
                format!("Open {group}"),
                cx,
                move |s, cx| {
                    s.select(None, false, cx);
                    s.group = Some(group.clone());
                    s.organize = false;
                },
            ));
        }
        panel = panel.child(filters);
        for (i, (key, channel)) in self.cache.sources.iter().enumerate() {
            let name = channel.title.chars().take(50).collect::<String>();
            let folder = self
                .cache
                .folders
                .get(key)
                .map(String::as_str)
                .unwrap_or("Ungrouped");
            let unread = channel
                .stories
                .iter()
                .filter(|a| !self.cache.read.contains(&a.id))
                .count();
            let source = key.clone();
            let mut line = row()
                .mt_4()
                .child(button(("view-feed", i), name, cx, move |s, cx| {
                    s.select(Some(source.clone()), false, cx);
                    s.organize = false;
                }))
                .child(format!("{folder} · {unread} unread"));
            if !self.busy {
                let target = key.clone();
                let remove = key.clone();
                let retry = key.clone();
                line = line
                    .child(button(("group-feed", i), "Set folder", cx, move |s, cx| {
                        let name = s
                            .group_input
                            .read(cx)
                            .value()
                            .trim()
                            .chars()
                            .take(80)
                            .collect::<String>();
                        if name.is_empty() {
                            s.cache.folders.remove(&target);
                        } else {
                            s.cache.folders.insert(target.clone(), name);
                        }
                        s.group = None;
                        s.persist();
                    }))
                    .child(button(("refresh-feed", i), "Refresh", cx, move |s, cx| {
                        s.refresh(vec![retry.clone()], cx)
                    }))
                    .child(button(("drop-feed", i), "Unsubscribe", cx, move |s, cx| {
                        s.cache.remove(&remove);
                        s.select(None, false, cx);
                        s.persist();
                    }));
            }
            panel = panel.child(line).child(
                div()
                    .mt_1()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(key.clone()),
            );
            if let Some(error) = self.cache.errors.get(key) {
                let state = if channel.stories.is_empty() {
                    "No offline articles"
                } else {
                    "Showing cached articles"
                };
                panel = panel.child(
                    div()
                        .text_sm()
                        .text_color(rgb(0xf1ba99))
                        .child(format!("{state} · {error}")),
                );
            }
        }
        panel
    }

    fn select(&mut self, source: Option<String>, saved: bool, cx: &mut Context<Self>) {
        self.source = source;
        self.saved = saved;
        self.group = None;
        self.unread = false;
        self.current = None;
        self.filter.update(cx, |field, cx| field.set("", cx));
    }

    fn in_scope(&self, key: &str) -> bool {
        self.source.as_deref().is_none_or(|s| s == key)
            && self
                .group
                .as_ref()
                .is_none_or(|g| self.cache.folders.get(key) == Some(g))
    }

    fn subscribe(&mut self, cx: &mut Context<Self>) {
        if self.organize || self.busy {
            return;
        }
        let url = self.address.read(cx).value().trim().to_owned();
        if url.is_empty() {
            self.status = "Enter a subscription source".into();
            cx.notify();
            return;
        }
        let url = if url.contains("://") {
            let Some(url) = public_url(&url) else {
                self.status = "Use a public HTTPS feed".into();
                cx.notify();
                return;
            };
            url
        } else {
            url
        };
        if !self.cache.sources.contains_key(&url) && self.cache.sources.len() >= MAX_SOURCES {
            self.status = format!("{MAX_SOURCES} subscription limit reached");
            cx.notify();
            return;
        }
        self.refresh(vec![url], cx);
    }
    fn refresh(&mut self, sources: Vec<String>, cx: &mut Context<Self>) {
        if self.busy || self.pending.is_some() || sources.is_empty() {
            return;
        }
        self.busy = true;
        self.status = "Refreshing…".into();
        cx.notify();
        let lib = self.lib.clone();
        let single = sources.len() == 1 && !self.organize;
        cx.spawn(async move |view, cx| {
            let mut failures = Vec::new();
            for source in sources {
                let (source, result) = cx
                    .background_executor()
                    .spawn({
                        let lib = lib.clone();
                        async move {
                            let next = fetch(&lib, &source);
                            (source, next)
                        }
                    })
                    .await;
                if view
                    .update(cx, |this, cx| {
                        match this.cache.refresh_result(&source, result) {
                            Ok(()) => {
                                if single && this.source.as_ref() != Some(&source) {
                                    this.select(Some(source), false, cx);
                                }
                            }
                            Err(e) => failures.push(e),
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = view.update(cx, |this, cx| {
                this.busy = false;
                this.status = match store_cache(&this.lib, &this.cache) {
                    Err(e) => format!("Offline cache write failed · {e}"),
                    Ok(()) if failures.is_empty() => "Updated · available offline".into(),
                    Ok(()) => format!("{} failed · cache kept · {}", failures.len(), failures[0]),
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn persist(&mut self) {
        self.status = match store_cache(&self.lib, &self.cache) {
            Ok(()) => "Offline library".into(),
            Err(e) => e,
        };
    }
}

impl News {
    // The provider renders cached titles directly. Mounting a Surface never
    // starts a refresh or sends article bodies, URLs or labels to Home.
    pub(crate) fn widget_panel(&self) -> impl IntoElement + 'static {
        let mut panel = div();
        let mut empty = true;
        for story in self
            .cache
            .sources
            .values()
            .flat_map(|channel| channel.stories.iter())
            .take(8)
        {
            let read = self.cache.read.contains(&story.id);
            let title = story.title.chars().take(120).collect::<String>();
            panel = panel.child(
                div()
                    .truncate()
                    .text_color(rgb(if read { MUTED } else { MINT }))
                    .child(title),
            );
            empty = false;
        }
        if empty {
            panel = panel.child("No articles yet");
        }
        panel
    }

    pub(crate) fn widget_count(&self, _grant: &crate::widgets::CountGrant) -> usize {
        self.cache
            .sources
            .values()
            .flat_map(|c| c.stories.iter())
            .filter(|s| !self.cache.read.contains(&s.id))
            .count()
    }
}

impl Render for News {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.organize {
            return self.manage(cx).into_any_element();
        }
        let query = self.filter.read(cx).value().to_lowercase();
        let mut sources = row()
            .child(button("all", "All", cx, |s, cx| s.select(None, false, cx)))
            .child(button("saved", "Saved", cx, |s, cx| {
                s.select(None, true, cx)
            }))
            .child(button(
                "unread",
                if self.unread { "Show read" } else { "Unread" },
                cx,
                |s, _| {
                    s.unread = !s.unread;
                    s.current = None;
                },
            ))
            .child(button("manage", "Organize", cx, |s, _| s.organize = true));
        if let Some(group) = &self.group {
            sources = sources.child(format!("Folder · {group}"));
        }
        for (i, (source, channel)) in self.cache.sources.iter().enumerate() {
            let key = source.clone();
            let name = channel.title.chars().take(26).collect::<String>();
            let label = if self.cache.errors.contains_key(source) {
                format!("! {name}")
            } else if self.source.as_ref() == Some(source) {
                format!("• {name}")
            } else {
                name
            };
            sources = sources.child(button(("source", i), label, cx, move |s, cx| {
                s.select(Some(key.clone()), false, cx)
            }));
        }
        let mut items: Vec<&Story> = if self.saved {
            self.cache.saved.values().collect()
        } else {
            self.cache
                .sources
                .iter()
                .filter(|(key, _)| self.in_scope(key))
                .flat_map(|(_, c)| c.stories.iter())
                .collect()
        };
        if self.unread {
            items.retain(|a| {
                !self.cache.read.contains(&a.id) || self.current.as_ref() == Some(&a.id)
            });
        }
        if !query.is_empty() {
            items.retain(|a| {
                a.title.to_lowercase().contains(&query) || a.text.to_lowercase().contains(&query)
            });
        }
        let story = self
            .current
            .as_ref()
            .and_then(|id| items.iter().find(|a| &a.id == id).copied())
            .or_else(|| items.first().copied());
        // Retain small row descriptions only. GPUI materializes the visible
        // range even when all 32 feeds are selected.
        let rows = items
            .iter()
            .map(|a| {
                (
                    a.id.clone(),
                    a.title.chars().take(100).collect::<String>(),
                    story.is_some_and(|v| v.id == a.id),
                )
            })
            .collect::<Vec<_>>();
        let list = uniform_list(
            "articles",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let (key, title, active) = &rows[i];
                        let key = key.clone();
                        div().h(px(51.)).pb_1().child(
                            div()
                                .id(("article", i))
                                .p_3()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(if *active { 0x34483d } else { PANEL }))
                                .text_color(rgb(if this.cache.read.contains(&key) {
                                    MUTED
                                } else {
                                    0xf0f2ed
                                }))
                                .child(div().truncate().child(title.clone()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.current = Some(key.clone());
                                    this.cache.last_read = Some(key.clone());
                                    this.cache.read.insert(key.clone());
                                    this.persist();
                                    cx.notify();
                                })),
                        )
                    })
                    .collect()
            }),
        )
        .w(px(230.))
        .h_full()
        .flex_shrink_0()
        .pr_2();
        let mut content = div()
            .flex_1()
            .min_w_0()
            .p_4()
            .bg(rgb(PANEL))
            .rounded_lg()
            .id("article-body")
            .overflow_y_scroll();
        if let Some(a) = story {
            let item = a.clone();
            let article_id = a.id.clone();
            let toggle_read = a.id.clone();
            let visible: Vec<String> = items.iter().map(|s| s.id.clone()).collect();
            let clipping = format!("{}\n\n{}\n{}", a.title, a.text, a.link)
                .trim_end()
                .to_string();
            content = content
                .child(div().text_xl().mb_3().child(a.title.clone()))
                .child(
                    row()
                        .child(button("stage", "Stage article", cx, move |_, cx| {
                            cx.emit(Share::Article {
                                id: article_id.clone(),
                                text: clipping.clone(),
                            })
                        }))
                        .child(button(
                            "star",
                            if self.cache.saved.contains_key(&a.id) {
                                "Unsave"
                            } else {
                                "Save offline"
                            },
                            cx,
                            move |s: &mut Self, _| {
                                if s.cache.saved.remove(&item.id).is_none() {
                                    if s.cache.saved.len() >= 200 {
                                        s.status = "Saved article limit reached".into();
                                        return;
                                    }
                                    s.cache.saved.insert(item.id.clone(), item.clone());
                                }
                                s.cache.prune();
                                s.persist();
                            },
                        ))
                        .child(button(
                            "toggle-read",
                            if self.cache.read.contains(&toggle_read) {
                                "Mark unread"
                            } else {
                                "Mark read"
                            },
                            cx,
                            move |s, _| {
                                if !s.cache.read.remove(&toggle_read) {
                                    s.cache.read.insert(toggle_read.clone());
                                }
                                s.persist();
                            },
                        ))
                        .child(button("all-read", "Read all", cx, move |s, _| {
                            s.cache.read.extend(visible.iter().cloned());
                            if s.unread {
                                s.current = None;
                            }
                            s.persist();
                        })),
                )
                .child(div().mt_4().line_height(px(23.)).child(a.text.clone()))
                .child(div().mt_3().text_color(rgb(MUTED)).child(a.link.clone()));
        } else {
            content = content.child("No articles here. Add a feed or change the filter.")
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                row()
                    .child(self.address.clone())
                    .child(button("subscribe", "Subscribe", cx, Self::subscribe))
                    .child(button("update", "Refresh", cx, |s: &mut Self, cx| {
                        s.refresh(
                            s.cache
                                .sources
                                .keys()
                                .filter(|key| s.in_scope(key))
                                .cloned()
                                .collect(),
                            cx,
                        )
                    })),
            )
            .child(
                div()
                    .id("channels")
                    .max_h(px(90.))
                    .overflow_y_scroll()
                    .child(sources),
            )
            .child(
                row().child(self.filter.clone()).child(
                    div()
                        .text_color(rgb(MINT))
                        .text_sm()
                        .max_w(px(360.))
                        .truncate()
                        .child(self.status.clone()),
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(list)
                    .child(content),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn atom_and_json_are_normalized_and_source_scoped() {
        let atom=br#"<feed xmlns="http://www.w3.org/2005/Atom"><title>Blog</title><entry><id>1</id><title>Main</title><content type="html">&lt;b&gt;hello&lt;/b&gt;</content></entry></feed>"#;
        let json=br#"{"version":"https://jsonfeed.org/version/1.1","items":[{"id":"1","content_text":"hello"}]}"#;
        let a = parse("one", atom).unwrap().stories.remove(0);
        let b = parse("two", json).unwrap().stories.remove(0);
        assert_eq!(a.text, b.text);
        assert_ne!(a.id, b.id);
        assert!(parse("other", b"<html/>").is_err());
    }
    #[test]
    fn rss_refresh_and_saved_snapshot_are_independent() {
        let lib = tempfile::tempdir().unwrap();
        let state = tempfile::tempdir().unwrap();
        let l = Library::new(state.path().into(), lib.path().into()).unwrap();
        std::fs::write(
            lib.path().join("file.xml"),
            include_bytes!("../../../apps/foundation/feed.xml"),
        )
        .unwrap();
        let mut cache = Cache::default();
        cache
            .apply("file.xml".into(), fetch(&l, "file.xml").unwrap())
            .unwrap();
        let first = cache.sources["file.xml"].stories[0].clone();
        cache.saved.insert(first.id.clone(), first);
        cache.sources.clear();
        store_cache(&l, &cache).unwrap();
        let offline = load_cache(&l).unwrap();
        assert_eq!(offline.saved.len(), 1);
        assert!(fetch(&l, "https://localhost").is_err());
    }
    #[test]
    fn preview_is_offline_and_cannot_turn_an_outline_into_a_library_read() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let l = Library::new(state.path().into(), root.path().into()).unwrap();
        let path = root.path().join("list.opml");
        std::fs::write(
            &path,
            r#"<opml version="2.0"><body>
            <outline text="Science"><outline text="Nature">
            <outline text="Birds" xmlUrl="https://news.example.org/bird?x=1&amp;y=2"/>
            <outline xmlUrl="https://news.example.org/bird?x=1&amp;y=2"/>
            </outline></outline>
            <outline xmlUrl="file:///tmp/private"/>
            <outline xmlUrl="feed.xml"/>
            <outline xmlUrl="../secret.xml"/>
            <outline xmlUrl="http://localhost/rss"/>
            <outline xmlUrl="https://user:secret@example.com/feed"/>
            <outline xmlUrl="https://127.0.0.1/feed"/>
            <outline xmlUrl="https://hidden.local/feed"/>
            <outline xmlUrl="https://localhost:443/news"/>
            <outline xmlUrl="https://news.example.org:82/"/>
            <outline type="include" url="https://ignored.example.com"/>
            </body></opml>"#,
        )
        .unwrap();
        let mut cache = Cache::default();
        let preview = preview_import(&l, "list.opml", &cache).unwrap();
        assert_eq!(preview.entries.len(), 1);
        assert!(cache.sources.is_empty());
        assert_eq!(preview.skipped, 10);
        let url = "https://news.example.org/bird?x=1&y=2";
        assert_eq!(
            preview.entries[url],
            ("Birds".into(), "Science / Nature".into())
        );
        let requests = cache.import(preview).unwrap();
        assert_eq!(requests, [url]);
        assert!(cache.sources[url].stories.is_empty());
        assert_eq!(cache.folders[url], "Science / Nature");
        assert!(preview_import(&l, "list.opml", &cache).is_err());
        assert!(preview_import(&l, "../list.opml", &cache).is_err());
        std::fs::write(&path, r#"<!DOCTYPE opml [<!ENTITY file SYSTEM "file:///etc/hosts">]><opml><body><outline xmlUrl="&file;"/></body></opml>"#).unwrap();
        assert!(preview_import(&l, "list.opml", &cache).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&path, root.path().join("link.opml")).unwrap();
            assert!(preview_import(&l, "link.opml", &cache).is_err());
        }
    }

    #[test]
    fn opml_round_trip_is_no_clobber_and_excludes_local_sources_and_article_text() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let lib = Library::new(state.path().into(), root.path().into()).unwrap();
        let url = "https://feeds.example.org/path?a=1&b=2";
        let mut cache = Cache::default();
        let mut channel = fetch(&lib, SAMPLE).unwrap();
        let article = channel.stories[0].text.clone();
        let title = "Birds & \"Bees\" <2026>";
        channel.title = title.into();
        cache
            .apply("private/family.xml".into(), channel.clone())
            .unwrap();
        cache.apply(url.into(), channel).unwrap();
        cache.folders.insert(url.into(), "A & B".into());
        assert_eq!(export_cache(&lib, &cache, "share.opml").unwrap(), 1);
        let xml = std::fs::read_to_string(lib.root.join("share.opml")).unwrap();
        assert!(!xml.contains("family.xml"));
        assert!(!xml.contains(&article));
        assert!(export_cache(&lib, &cache, "share.opml").is_err());
        assert!(export_cache(&lib, &cache, "../private.opml").is_err());
        let preview = preview_import(&lib, "share.opml", &Cache::default()).unwrap();
        assert_eq!(preview.entries[url], (title.into(), "A & B".into()));
    }

    #[test]
    fn failed_refresh_preserves_read_state_and_local_snapshots() {
        let state = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let lib = Library::new(state.path().into(), root.path().into()).unwrap();
        let mut cache = Cache::default();
        let source = "feed.xml";
        let channel = fetch(&lib, SAMPLE).unwrap();
        let first = channel.stories[0].clone();
        cache.apply(source.into(), channel.clone()).unwrap();
        cache.read.insert(first.id.clone());
        cache.last_read = Some(first.id.clone());
        cache.saved.insert(first.id.clone(), first.clone());
        cache.folders.insert(source.into(), "Clips".into());
        assert!(cache.refresh_result(source, fetch(&lib, source)).is_err());
        store_cache(&lib, &cache).unwrap();
        let mut restored = load_cache(&lib).unwrap();
        assert_eq!(restored.sources[source].stories[0].id, first.id);
        assert!(restored.read.contains(&first.id));
        assert_eq!(restored.last_read.as_deref(), Some(first.id.as_str()));
        assert!(restored.errors.contains_key(source));
        restored.refresh_result(source, Ok(channel)).unwrap();
        assert!(!restored.errors.contains_key(source));
        restored.remove(source);
        assert!(restored.folders.is_empty());
        assert!(restored.read.contains(&first.id));
        restored.saved.clear();
        restored.prune();
        assert!(restored.read.is_empty() && restored.last_read.is_none());
    }
}
