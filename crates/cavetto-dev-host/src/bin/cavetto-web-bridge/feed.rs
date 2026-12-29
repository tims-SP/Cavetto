//! Local Web Preview uses the same bounded Reader parser as the native host.
//! The browser supplies XML bytes, never a filename, URL or path to resolve.

use super::Args;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

pub(super) const ROUTE: &str = "/bridge/feed/parse";
pub(super) const LIMIT: usize = cavetto_foundation::WEB_FEED_LIMIT;
pub(super) const OPML_REQUEST_LIMIT: usize = LIMIT * 6 + 2 * 1024 * 1024;
const INVALID: &str = "Choose a valid UTF-8 RSS or Atom file up to 2 MiB with 1–64 articles.";
const UNAVAILABLE: &str = "The local Reader could not process this file. Try again.";

pub(super) struct Reader {
    pub records: Value,
    explicit: bool,
    installed: bool,
    parser: Arc<Semaphore>,
}

impl Reader {
    pub fn load(args: &Args) -> Result<Option<Arc<Self>>, &'static str> {
        let shell = matches!(
            args.bundle.file_name().and_then(|s| s.to_str()),
            Some("shell.js" | "shell.debug.js" | "shell.dev.js")
        );
        if !shell || args.project.is_some() {
            return if args.feed.is_some() {
                Err("--feed requires the Foundation shell")
            } else {
                Ok(None)
            };
        }
        let welcome = args.web_root.join("apps/foundation/welcome.xml");
        let source = args.feed.as_ref().unwrap_or(&welcome);
        if !source.is_file() {
            return Err("Reader requires a regular file");
        }
        let records = cavetto_foundation::web_feed(source).map_err(|_| INVALID)?;
        Ok(Some(Arc::new(Self {
            records,
            explicit: args.feed.is_some(),
            installed: args.installation.is_some(),
            parser: Arc::new(Semaphore::new(1)),
        })))
    }

    pub fn source(&self) -> &'static str {
        if self.explicit {
            "override"
        } else {
            "welcome"
        }
    }

    pub async fn parse(&self, xml: Vec<u8>) -> Result<Vec<u8>, (&'static str, &'static str)> {
        if self.explicit {
            return Err(("403 Forbidden", "Reader is using the requested feed."));
        }
        // A verified release identifies the publisher. Its article.read@1
        // contract does not itself grant a browser file selection.
        if self.installed {
            return Err((
                "403 Forbidden",
                "This installation has no local Reader picker grant.",
            ));
        }
        if xml.is_empty() || xml.len() > LIMIT {
            return Err(("400 Bad Request", INVALID));
        }
        // A timed-out blocking parser keeps its permit until it actually
        // retires. Repeated selections cannot create a queue of parser jobs.
        let permit = self
            .parser
            .clone()
            .try_acquire_owned()
            .map_err(|_| ("429 Too Many Requests", UNAVAILABLE))?;
        let parse = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let records = cavetto_foundation::web_feed_bytes(&xml).map_err(|_| INVALID)?;
            serde_json::to_vec(&records).map_err(|_| UNAVAILABLE)
        });
        match tokio::time::timeout(Duration::from_secs(5), parse).await {
            Ok(Ok(Ok(records))) => Ok(records),
            Ok(Ok(Err(message))) => Err(("400 Bad Request", message)),
            _ => Err(("503 Service Unavailable", UNAVAILABLE)),
        }
    }
    pub async fn opml(&self, input: Vec<u8>, export: bool) -> Result<Vec<u8>, (&'static str, &'static str)> {
        if self.explicit || self.installed { return Err(("403 Forbidden", "OPML is unavailable for this Reader.")); }
        if input.is_empty() || input.len() > OPML_REQUEST_LIMIT { return Err(("400 Bad Request", "Invalid local OPML request")); }
        let permit=self.parser.clone().try_acquire_owned().map_err(|_| ("429 Too Many Requests",UNAVAILABLE))?;
        let parse=tokio::task::spawn_blocking(move || {
            let _permit=permit;
            let value=if export {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Export { catalog:cavetto_host_feeds::directory::Directory, name:String }
                let request:Export=serde_json::from_slice(&input).map_err(|_| INVALID)?;
                let (count,text)=request.catalog.cache().and_then(|cache|cache.export_opml(&request.name)).map_err(|_| INVALID)?;
                serde_json::json!({"count":count,"text":text})
            } else {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Preview { text:String, catalog:cavetto_host_feeds::directory::Directory }
                let request:Preview=serde_json::from_slice(&input).map_err(|_| INVALID)?;
                serde_json::to_value(cavetto_host_feeds::directory::preview_with(request.text.as_bytes(),&request.catalog).map_err(|_| INVALID)?).map_err(|_| INVALID)?
            };
            serde_json::to_vec(&value).map_err(|_| UNAVAILABLE)
        });
        match tokio::time::timeout(Duration::from_secs(5),parse).await {
            Ok(Ok(Ok(value)))=>Ok(value), Ok(Ok(Err(message)))=>Err(("400 Bad Request",message)),
            _=>Err(("503 Service Unavailable",UNAVAILABLE)),
        }
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use serde_json::json;

    #[tokio::test]
    async fn local_feed_is_bounded_and_never_echoes_private_parser_errors() {
        let reader = Reader {
            records: json!([]),
            explicit: false,
            installed: false,
            parser: Arc::new(Semaphore::new(1)),
        };
        let valid = br#"<rss version="2.0"><channel><title>News</title><item><title>Chosen</title><description>Story</description></item></channel></rss>"#;
        let bytes = reader.parse(valid.to_vec()).await.unwrap();
        let records: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(records[0]["reader"]["title"], "Chosen");
        assert_eq!(records, cavetto_foundation::web_feed_bytes(valid).unwrap());
        for rejected in [
            Vec::new(),
            b"<private-path>".to_vec(),
            vec![0xff],
            vec![b'a'; LIMIT + 1],
        ] {
            assert_eq!(
                reader.parse(rejected).await,
                Err(("400 Bad Request", INVALID))
            );
        }
        let _busy = reader.parser.try_acquire().unwrap();
        assert_eq!(
            reader.parse(valid.to_vec()).await.unwrap_err().0,
            "429 Too Many Requests"
        );
    }

    #[tokio::test]
    async fn only_a_default_shell_accepts_a_selected_document() {
        let standalone = Args::try_parse_from(["bridge"]).unwrap();
        assert!(Reader::load(&standalone).unwrap().is_none());
        let mut shell = Args::try_parse_from(["bridge", "--bundle", "dist/shell.js"]).unwrap();
        shell.web_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let welcome = Reader::load(&shell).unwrap().unwrap();
        assert_eq!(welcome.source(), "welcome");
        shell.installation = Some("installed".into());
        let installed = Reader::load(&shell).unwrap().unwrap();
        assert_eq!(installed.records, welcome.records);
        assert_eq!(
            installed.parse(Vec::new()).await.unwrap_err().0,
            "403 Forbidden"
        );
        shell.installation = None;
        shell.feed = Some(shell.web_root.join("tests/fixtures/foundation.xml"));
        let fixed = Reader::load(&shell).unwrap().unwrap();
        assert_eq!(fixed.source(), "override");
        assert_ne!(welcome.records, fixed.records);
        assert_eq!(
            fixed.parse(Vec::new()).await.unwrap_err().0,
            "403 Forbidden"
        );
    }
}
