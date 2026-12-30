use sha2::{Digest, Sha256};

#[derive(Clone)]
pub(super) struct Collection {
    base: String,
    label: String,
}

impl Collection {
    pub(super) fn parse(input: &str) -> Option<Self> {
        if input.len() > 2048 || !input.is_ascii() {
            return None;
        }
        let address = input.strip_prefix("https://")?;
        let (host, path) = address.split_once('/')?;
        let directory = path.strip_suffix('/')?;
        if !valid_host(host) || !directory.split('/').all(valid_segment) {
            return None;
        }
        let label = format!("{host} /{path}");
        if label
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| {
                word.eq_ignore_ascii_case("bearer")
                    || word.eq_ignore_ascii_case("password")
                    || word.eq_ignore_ascii_case("token")
            })
        {
            return None;
        }
        Some(Self {
            base: input.to_owned(),
            label,
        })
    }

    pub(super) fn resource(&self, leaf: &str) -> Option<String> {
        if !valid_segment(leaf) {
            return None;
        }
        Some(format!("{}{leaf}", self.base))
    }

    pub(super) fn label(&self) -> &str {
        &self.label
    }

    pub(super) fn stamp(&self) -> String {
        format!("{:x}", Sha256::digest(self.base.as_bytes()))
    }
}

fn valid_host(host: &str) -> bool {
    let Some((_, suffix)) = host.rsplit_once('.') else {
        return false;
    };
    host.len() <= 253
        && suffix.len() >= 2
        && suffix != "localhost"
        && suffix.bytes().all(|b| b.is_ascii_lowercase())
        && host.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && !part.starts_with("xn--")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn valid_segment(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 255
        && !value.starts_with('.')
        && !value.ends_with('.')
        && !value.contains("..")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[cfg(test)]
mod tests;
