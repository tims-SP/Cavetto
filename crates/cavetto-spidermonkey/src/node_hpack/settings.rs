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
        let wire = input.as_str().filter(|s| s.len() <= 56).ok_or("EINVAL: invalid HTTP/2 settings")?;
        let bytes = STANDARD.decode(wire).map_err(|_| "EINVAL: invalid HTTP/2 settings")?;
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
        builder.max_concurrent_streams(self.streams.unwrap_or(32))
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
