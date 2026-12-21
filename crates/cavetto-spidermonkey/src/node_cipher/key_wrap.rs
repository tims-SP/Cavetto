//! RFC 3394 with the standard integrity constant. RustCrypto checks the
//! integrity of the complete wrapped key before any output is returned.
use super::{invalid, MAX_MESSAGE, R};
use zeroize::Zeroizing;
pub(super) struct KeyWrap {
    key: Zeroizing<Vec<u8>>,
    encrypt: bool,
    used: bool,
}
impl KeyWrap {
    pub(super) fn open(name: &str, key: &[u8], iv: &[u8], encrypt: bool) -> R<Self> {
        let n = match name {
            "id-aes128-wrap" => 16,
            "id-aes192-wrap" => 24,
            "id-aes256-wrap" => 32,
            _ => return Err(invalid()),
        };
        if n != key.len() || iv != [0xa6; 8] {
            return Err(invalid());
        }
        Ok(Self {
            key: Zeroizing::new(key.to_vec()),
            encrypt,
            used: false,
        })
    }
    pub(super) fn update(&mut self, input: &[u8]) -> R<Vec<u8>> {
        if self.used
            || input.len() > MAX_MESSAGE
            || input.len() % 8 != 0
            || input.len() < if self.encrypt { 16 } else { 24 }
        {
            return Err(invalid());
        }
        let mut out = Zeroizing::new(vec![
            0;
            if self.encrypt {
                input.len() + 8
            } else {
                input.len() - 8
            }
        ]);
        macro_rules! run {
            ($t:ty) => {{
                let kek = <$t>::try_from(self.key.as_slice()).map_err(|_| invalid())?;
                if self.encrypt {
                    kek.wrap(input, &mut out)
                } else {
                    kek.unwrap(input, &mut out)
                }
            }};
        }
        match self.key.len() {
            16 => run!(aes_kw::KekAes128),
            24 => run!(aes_kw::KekAes192),
            32 => run!(aes_kw::KekAes256),
            _ => return Err(invalid()),
        }
        .map_err(|_| invalid())?;
        self.used = true;
        Ok(std::mem::take(&mut *out))
    }
    pub(super) fn finish(self) -> R<Vec<u8>> {
        if !self.used {
            return Err(invalid());
        }
        Ok(Vec::new())
    }
}
