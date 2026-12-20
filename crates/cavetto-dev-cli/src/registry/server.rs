//! A bounded local HTTP/1.1 service, independent of the dev-control listener.
//! No request can supply a public key, touch an installed profile or run JS.
use super::{
    store::Store, token, write_new, Release, Serve, BINARY, CATALOG, JSON, REQUEST_TIMEOUT,
};
use anyhow::{ensure, Result};
use cavetto_core::app::MAX_PACKAGE_BYTES;
use cavetto_registry_client::DESKTOP_PREFIX;
use http_body_util::{BodyExt, Full};
use hyper::{
    body::{Bytes, Incoming},
    header,
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode,
};
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use std::{
    convert::Infallible,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::Semaphore, task::JoinSet};
use uuid::Uuid;

const MAX_CONNECTIONS: usize = 4;
type Reply = Response<Full<Bytes>>;
type HttpResult<T> = Result<T, StatusCode>;

struct Service {
    authority: String,
    read: String,
    desktop: Option<String>,
    publish: String,
    store: Mutex<Store>,
    operations: Arc<Semaphore>,
}

impl Service {
    fn authorize(&self, request: &Request<Incoming>) -> HttpResult<()> {
        let headers = request.headers();
        if request.uri().authority().is_some()
            || request.uri().query().is_some()
            || headers.contains_key(header::ORIGIN)
            || headers.get_all(header::HOST).iter().count() != 1
            || headers[header::HOST] != self.authority
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        let expected = match *request.method() {
            Method::GET => &self.read,
            Method::POST => &self.publish,
            _ => return Err(StatusCode::METHOD_NOT_ALLOWED),
        };
        let mut auth = headers.get_all(header::AUTHORIZATION).iter();
        let value = auth.next().ok_or(StatusCode::UNAUTHORIZED)?;
        let desktop_read = *request.method() == Method::GET
            && self
                .desktop
                .as_deref()
                .is_some_and(|token| bool::from(value.as_bytes().ct_eq(token.as_bytes())));
        if auth.next().is_some()
            || !(desktop_read || bool::from(value.as_bytes().ct_eq(expected.as_bytes())))
        {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(())
    }
}

fn response(status: StatusCode, content_type: &'static str, data: impl Into<Bytes>) -> Reply {
    let mut reply = Response::new(Full::new(data.into()));
    *reply.status_mut() = status;
    reply.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static(content_type),
    );
    reply.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    reply.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    reply
}

enum Operation {
    List,
    Download(Release),
    Publish(Release, Bytes),
}

impl Operation {
    async fn parse(request: Request<Incoming>) -> HttpResult<Self> {
        let path = request.uri().path();
        let read = request.method() == Method::GET;
        let length = request
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok());
        if request.headers().contains_key(header::TRANSFER_ENCODING)
            || request.headers().contains_key(header::CONTENT_ENCODING)
            || (read && length.unwrap_or(0) != 0)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        if read && path == CATALOG {
            return Ok(Self::List);
        }
        let release = path
            .strip_prefix(CATALOG)
            .and_then(|suffix| suffix.strip_prefix('/'))
            .and_then(|rest| rest.split_once('/'))
            .and_then(|(id, version)| Release::parse(id, version))
            .ok_or(StatusCode::NOT_FOUND)?;
        if read {
            return Ok(Self::Download(release));
        }
        if !request
            .headers()
            .get(header::CONTENT_TYPE)
            .is_some_and(|value| value == BINARY)
        {
            return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
        let length = length.ok_or(StatusCode::LENGTH_REQUIRED)?;
        if length > MAX_PACKAGE_BYTES {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        // Do not retain a collection of one-byte frames. Allocate only
        // the bounded, authenticated content length and stream into it.
        let mut body = request.into_body();
        let mut bytes = Vec::with_capacity(length);
        while let Some(frame) = body.frame().await {
            let chunk = frame
                .map_err(|_| StatusCode::BAD_REQUEST)?
                .into_data()
                .map_err(|_| StatusCode::BAD_REQUEST)?;
            if chunk.len() > length - bytes.len() {
                return Err(StatusCode::BAD_REQUEST);
            }
            bytes.extend_from_slice(&chunk);
        }
        if bytes.len() != length {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(Self::Publish(release, bytes.into()))
    }

    fn execute(self, store: &mut Store) -> HttpResult<Reply> {
        match self {
            Self::List => Ok(response(
                StatusCode::OK,
                JSON,
                store
                    .list()
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            )),
            Self::Download(release) => {
                Ok(response(StatusCode::OK, BINARY, store.download(&release)?))
            }
            Self::Publish(release, bytes) => {
                let (status, digest) = store.publish(release, &bytes)?;
                Ok(response(status, JSON, json!({"digest":digest}).to_string()))
            }
        }
    }
}

async fn handle(service: Arc<Service>, request: Request<Incoming>) -> HttpResult<Reply> {
    service.authorize(&request)?;
    // A dropped HTTP connection cannot cancel a disk operation already
    // in flight. Hold its slot until the worker actually finishes.
    let permit = Arc::clone(&service.operations)
        .try_acquire_owned()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let operation = Operation::parse(request).await?;
    // Slow disk and verification must not block accepting connections, body
    // timeouts, or the shutdown signal. Publication and inventory are ordered.
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let mut store = service
            .store
            .lock()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        operation.execute(&mut store)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

async fn connection(socket: tokio::net::TcpStream, service: Arc<Service>) {
    let handler = service_fn(move |request| {
        let service = Arc::clone(&service);
        async move {
            // Never reflect errors, credentials, local paths or request bytes.
            let response = handle(service, request).await.unwrap_or_else(|status| {
                response(status, JSON, json!({"status":status.as_u16()}).to_string())
            });
            Ok::<_, Infallible>(response)
        }
    });
    let http = http1::Builder::new()
        .max_headers(32)
        .max_buf_size(32 * 1024)
        .keep_alive(false)
        .serve_connection(TokioIo::new(socket), handler);
    let _ = tokio::time::timeout(REQUEST_TIMEOUT, http).await;
}

struct Ready {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl Drop for Ready {
    fn drop(&mut self) {
        if self
            .path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() == self.bytes.len() as u64)
            && fs::read(&self.path).is_ok_and(|current| current == self.bytes)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

async fn listen(options: &Serve, store: Store, read: String, publish: String) -> Result<Value> {
    let listener = TcpListener::bind(options.listen).await?;
    let address = listener.local_addr()?;
    let url = format!("http://{address}");
    let authority = if address.port() == 80 {
        address.to_string().trim_end_matches(":80").to_owned()
    } else {
        address.to_string()
    };
    // Access is a separate ephemeral capability, never a copy of the
    // CLI read or publish token. Its lifetime ends with this listener.
    let desktop = options.desktop_access.as_ref().map(|_| {
        format!(
            "{DESKTOP_PREFIX}{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        )
    });
    let service = Arc::new(Service {
        authority,
        desktop: desktop.as_ref().map(|read| format!("Bearer {read}")),
        read,
        publish,
        store: Mutex::new(store),
        operations: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
    });
    #[cfg(unix)]
    let shutdown = {
        use tokio::signal::unix::{signal, SignalKind};
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        async move {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
            std::io::Result::Ok(())
        }
    };
    #[cfg(not(unix))]
    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);
    // Publish after binding. A failure creating either file removes only
    // our own unchanged one. Keep the public ready file free of credentials.
    let access = if let (Some(path), Some(read)) = (&options.desktop_access, desktop) {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        ensure!(
            !parent
                .canonicalize()?
                .starts_with(options.root.canonicalize()?),
            "Keep desktop access outside the registry data directory."
        );
        let bytes = serde_json::to_vec(&json!({"url":url,"read":read}))?;
        write_new(path, &bytes)?;
        Some(Ready {
            path: path.clone(),
            bytes,
        })
    } else {
        None
    };
    let ready = if let Some(path) = &options.ready_file {
        let bytes = serde_json::to_vec(&json!({"url":url,"session":Uuid::new_v4().to_string()}))?;
        write_new(path, &bytes)?;
        Some(Ready {
            path: path.clone(),
            bytes,
        })
    } else {
        None
    };
    eprintln!("registry listening at {url}");
    let mut jobs = JoinSet::new();
    loop {
        tokio::select! {
            stopped = &mut shutdown => {
                stopped?;
                break;
            }
            result = listener.accept(), if jobs.len() < MAX_CONNECTIONS => {
                let (socket, _) = result?;
                jobs.spawn(connection(socket, Arc::clone(&service)));
            }
            _ = jobs.join_next(), if !jobs.is_empty() => {}
        }
    }
    drop(listener);
    drop(ready);
    drop(access);
    while jobs.join_next().await.is_some() {}
    Ok(json!({"stopped":true}))
}

pub(super) fn serve(options: &Serve) -> Result<Value> {
    ensure!(
        options.listen.ip().is_loopback(),
        "registry requires numeric loopback"
    );
    let read = format!("Bearer {}", token(&options.read_token_file)?);
    let publish = format!("Bearer {}", token(&options.publish_token_file)?);
    ensure!(
        !bool::from(read.as_bytes().ct_eq(publish.as_bytes())),
        "reader and publisher credentials must differ"
    );
    let store = Store::open(options)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(listen(options, store, read, publish))
}
