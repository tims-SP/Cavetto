//! Initial HTTP/2 settings on an already authorized transport. The peer must
//! receive only values the local h2 codec is configured to enforce.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::Value;

#[derive(Clone, Copy, Default)]
pub(crate) struct Settings {
    table: Option<u32>,
    push: Option<bool>,
    streams: Option<u32>,
    window: Option<u32>,
    frame: Option<u32>,
    headers: Option<u32>,
    connect: bool,
}

impl Settings {
    pub(crate) fn decode(input: &Value, server: bool) -> Result<Self, String> {
        let mut options = Self::default();
        if input.is_null() {
            return Ok(options);
        }
        // Seven standard 6-byte parameters. Never allocate based on an
        // unchecked argument from a guest, even if it bypasses the JS API.
        let wire = input
            .as_str()
            .filter(|s| s.len() <= 56)
            .ok_or("EINVAL: invalid HTTP/2 settings")?;
        let bytes = STANDARD
            .decode(wire)
            .map_err(|_| "EINVAL: invalid HTTP/2 settings")?;
        if bytes.len() % 6 != 0 {
            return Err("EINVAL: invalid HTTP/2 settings length".into());
        }
        for pair in bytes.chunks_exact(6) {
            let id = u16::from_be_bytes([pair[0], pair[1]]);
            let value = u32::from_be_bytes([pair[2], pair[3], pair[4], pair[5]]);
            match id {
                1 if value <= super::DEFAULT_TABLE_SIZE as u32 => options.table = Some(value),
                2 if !server && value <= 1 => options.push = Some(value != 0),
                3 if !server || value <= 32 => options.streams = Some(value),
                4 if value <= 0x7fff_ffff => options.window = Some(value),
                5 if (16384..=32768).contains(&value) => options.frame = Some(value),
                6 if value <= super::LIST_LIMIT as u32 => options.headers = Some(value),
                8 if server && value <= 1 => options.connect = value != 0,
                _ => return Err("ENOTSUP: unsupported HTTP/2 setting or resource limit".into()),
            }
        }
        Ok(options)
    }

    pub(crate) fn client(self) -> h2::client::Builder {
        let mut builder = h2::client::Builder::new();
        builder.max_header_list_size(self.headers.unwrap_or(super::LIST_LIMIT as u32));
        if let Some(size) = self.table {
            builder.header_table_size(size);
        }
        if let Some(push) = self.push {
            builder.enable_push(push);
        }
        if let Some(limit) = self.streams {
            builder.max_concurrent_streams(limit);
        }
        if let Some(size) = self.window {
            builder.initial_window_size(size);
        }
        if let Some(size) = self.frame {
            builder.max_frame_size(size);
        }
        builder
    }

    pub(crate) fn server(self) -> h2::server::Builder {
        let mut builder = h2::server::Builder::new();
        builder
            .max_concurrent_streams(self.streams.unwrap_or(32))
            .max_header_list_size(self.headers.unwrap_or(super::LIST_LIMIT as u32));
        if let Some(size) = self.table {
            builder.header_table_size(size);
        }
        if let Some(size) = self.window {
            builder.initial_window_size(size);
        }
        if let Some(size) = self.frame {
            builder.max_frame_size(size);
        }
        if self.connect {
            builder.enable_connect_protocol();
        }
        builder
    }
}

// h2 0.4 handles SETTINGS and ACK but exposes neither the transactions nor
// their full contents. Observe stream-zero control frames, after TLS, in both
// directions. A peer update is reported when h2 writes its ACK. Our update is
// reported only when the peer ACKs a frame we actually wrote.
enum Control {
    Settings(Value),
    Ack,
    Ping { ack: bool, bytes: [u8; 8] },
}

#[derive(Default)]
struct Frames {
    ping: Option<bool>,
    skip: usize,
    scratch: [u8; 9],
    used: usize,
    remaining: usize,
    changes: Value,
}

impl Frames {
    fn consume(&mut self, mut bytes: &[u8], mut frame: impl FnMut(Control)) {
        while !bytes.is_empty() {
            if self.skip != 0 {
                let n = self.skip.min(bytes.len());
                self.skip -= n;
                bytes = &bytes[n..];
                continue;
            }
            let width = if self.ping.is_some() {
                8
            } else if self.remaining == 0 {
                9
            } else {
                6
            };
            let n = (width - self.used).min(bytes.len());
            self.scratch[self.used..self.used + n].copy_from_slice(&bytes[..n]);
            bytes = &bytes[n..];
            self.used += n;
            if self.used < width {
                continue;
            }
            self.used = 0;
            let data = &self.scratch;
            if let Some(ack) = self.ping.take() {
                let mut bytes = [0; 8];
                bytes.copy_from_slice(&data[..8]);
                frame(Control::Ping { ack, bytes });
                continue;
            }
            if width == 9 {
                let len = u32::from_be_bytes([0, data[0], data[1], data[2]]) as usize;
                let ack = data[4] & 1 != 0;
                if data[3] == 6 && len == 8 && super::id(&data[5..]) == Some(0) {
                    self.ping = Some(ack);
                    continue;
                }
                if data[3] != 4
                    || super::id(&data[5..]) != Some(0)
                    || len % 6 != 0
                    || (ack && len != 0)
                {
                    self.skip = len;
                    continue;
                }
                if ack {
                    frame(Control::Ack);
                    continue;
                }
                self.changes = serde_json::json!({});
                self.remaining = len;
            } else {
                // Keep only the last value of each supported setting. Even
                // a long sequence of unknown IDs has constant memory cost.
                let id = u16::from_be_bytes([data[0], data[1]]);
                let value = u32::from_be_bytes([data[2], data[3], data[4], data[5]]);
                match id {
                    1 => self.changes["headerTableSize"] = value.into(),
                    2 => self.changes["enablePush"] = (value != 0).into(),
                    3 => self.changes["maxConcurrentStreams"] = value.into(),
                    4 => self.changes["initialWindowSize"] = value.into(),
                    5 => self.changes["maxFrameSize"] = value.into(),
                    6 => {
                        self.changes["maxHeaderSize"] = value.into();
                        self.changes["maxHeaderListSize"] = value.into();
                    }
                    8 => self.changes["enableConnectProtocol"] = (value != 0).into(),
                    _ => {}
                }
                self.remaining -= 6;
            }
            if self.remaining == 0 {
                frame(Control::Settings(self.changes.take()));
            }
        }
    }
}

struct PeerUpdate {
    fields: Value,
    following_ack: Option<Value>,
}

pub(super) struct Exchange {
    pings: super::ping::Capture,
    sent: Frames,
    received: Frames,
    local: Option<Value>,
    remote: std::collections::VecDeque<PeerUpdate>,
    notify: Box<dyn Fn(Value) + Send + Sync>,
}

impl Exchange {
    pub(super) fn new(
        server: bool,
        notify: impl Fn(Value) + Send + Sync + 'static,
        pings: super::ping::Capture,
    ) -> Self {
        let preface = Frames {
            skip: 24,
            ..Default::default()
        };
        let (sent, received) = if server {
            (Frames::default(), preface)
        } else {
            (preface, Frames::default())
        };
        Self {
            pings,
            sent,
            received,
            local: None,
            remote: Default::default(),
            notify: Box::new(notify),
        }
    }

    pub(super) fn read(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let mut overflow = false;
        self.received.consume(bytes, |update| {
            if let Control::Settings(fields) = update {
                // h2 ACKs each peer frame before processing another one. The
                // transport can nevertheless supply several frames per read.
                if self.remote.len() >= 32 {
                    overflow = true;
                } else {
                    self.remote.push_back(PeerUpdate {
                        fields,
                        following_ack: None,
                    });
                }
            } else if matches!(update, Control::Ack) {
                if let Some(settings) = self.local.take() {
                    // A peer SETTINGS and the ACK of our own settings can
                    // share a read. Keep that order without publishing the
                    // peer update before h2 has accepted and ACKed it.
                    if let Some(peer) = self.remote.back_mut() {
                        peer.following_ack = Some(settings);
                    } else {
                        (self.notify)(serde_json::json!({"localSettings":settings}));
                    }
                }
            }
        });
        if overflow {
            return Err(std::io::Error::other(
                "HTTP/2 pending settings budget exceeded",
            ));
        }
        Ok(())
    }

    pub(super) fn written(&mut self, bytes: &[u8]) {
        self.sent.consume(bytes, |update| match update {
            Control::Settings(fields) => self.local = Some(fields),
            Control::Ack => {
                if let Some(peer) = self.remote.pop_front() {
                    (self.notify)(serde_json::json!({"remoteSettings":peer.fields}));
                    if let Some(settings) = peer.following_ack {
                        (self.notify)(serde_json::json!({"localSettings":settings}));
                    }
                }
            }
            Control::Ping { ack: false, bytes } => self.pings.sent(bytes),
            Control::Ping { ack: true, bytes } => (self.notify)(serde_json::json!({"ping":bytes})),
        });
    }
}

/// The h2 public connection API permits only these live changes. Never
/// inject an independent frame behind h2's flow-control or ACK state.
pub(crate) enum Change {
    Ping,
    StreamWindow(u32),
    ExtendedConnect,
    ConnectionWindow(u32),
}

impl Change {
    pub(crate) fn decode(name: &str, value: &Value, server: bool) -> Result<Self, String> {
        if name == "ping" && value == true {
            return Ok(Self::Ping);
        }
        if server && name == "enableConnectProtocol" && value == true {
            return Ok(Self::ExtendedConnect);
        }
        let size = value
            .as_u64()
            .filter(|n| *n <= 0x7fff_ffff)
            .ok_or("EINVAL: invalid HTTP/2 window")? as u32;
        match name {
            "initialWindowSize" => Ok(Self::StreamWindow(size)),
            "localWindowSize" => Ok(Self::ConnectionWindow(size)),
            _ => Err("ENOTSUP: unsupported live HTTP/2 setting".into()),
        }
    }
}
