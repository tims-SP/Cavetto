//! Per-generation TLS ticket domains for preauthorized raw TCP servers.
//! rustls owns encryption, authentication, automatic key erasure and rolling.
//! Only a fingerprint is used here. No Node keys or session bytes are logged.
use rustls::server::ProducesTickets;
use sha2::Digest;
use std::{
    collections::VecDeque,
    sync::{Arc, RwLock},
};

type Provider = Arc<dyn ProducesTickets>;
type Domain = [u8; 32];

#[derive(Default)]
pub(super) struct Domains(VecDeque<(Domain, Provider)>);

impl Domains {
    pub(super) fn select(&mut self, bytes: &[u8]) -> Result<Provider, String> {
        if bytes.len() != 48 {
            return Err("EINVAL: expected 48 ticket key bytes".into());
        }
        let fingerprint: Domain = sha2::Sha256::digest(bytes).into();
        let provider = if let Some(index) = self.0.iter().position(|(id, _)| id == &fingerprint) {
            self.0
                .remove(index)
                .ok_or("EIO: ticket domain unavailable")?
                .1
        } else {
            // Bound the cache without evicting any domain in use by a live listener.
            if self.0.len() >= 32 {
                let index = self
                    .0
                    .iter()
                    .position(|(_, provider)| Arc::strong_count(provider) == 1)
                    .ok_or("ENOBUFS: too many active ticket domains")?;
                self.0.remove(index);
            }
            rustls::crypto::ring::Ticketer::new()
                .map_err(|_| "EIO: TLS ticket provider unavailable")?
        };
        self.0.push_back((fingerprint, provider.clone()));
        Ok(provider)
    }
}

#[derive(Debug)]
pub(super) struct Switch(RwLock<Option<Provider>>);
impl Switch {
    pub(super) fn new(provider: Provider) -> Self {
        Self(RwLock::new(Some(provider)))
    }
    pub(super) fn disabled() -> Self {
        Self(RwLock::new(None))
    }
    pub(super) fn rotate(&self, provider: Provider) -> Result<(), String> {
        let mut slot = self
            .0
            .write()
            .map_err(|_| "EIO: ticket state unavailable")?;
        if slot.is_some() {
            *slot = Some(provider);
        }
        Ok(())
    }
    pub(super) fn disable(&self) {
        if let Ok(mut slot) = self.0.write() {
            *slot = None;
        }
    }
}
impl ProducesTickets for Switch {
    fn enabled(&self) -> bool {
        self.0
            .read()
            .is_ok_and(|slot| slot.as_ref().is_some_and(|p| p.enabled()))
    }
    fn lifetime(&self) -> u32 {
        self.0
            .read()
            .ok()
            .and_then(|slot| slot.as_ref().map(|p| p.lifetime()))
            .unwrap_or(0)
    }
    fn encrypt(&self, plain: &[u8]) -> Option<Vec<u8>> {
        self.0.read().ok()?.as_ref()?.encrypt(plain)
    }
    fn decrypt(&self, cipher: &[u8]) -> Option<Vec<u8>> {
        self.0.read().ok()?.as_ref()?.decrypt(cipher)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotations_are_scoped_to_one_listener_and_generation() {
        let mut domains = Domains::default();
        let first = Switch::new(domains.select(&[1; 48]).unwrap());
        let second = Switch::new(domains.select(&[1; 48]).unwrap());
        let unrelated = Switch::new(Domains::default().select(&[1; 48]).unwrap());
        let old = first.encrypt(b"test session").unwrap();
        assert!(second.decrypt(&old).is_some());
        assert!(unrelated.decrypt(&old).is_none());
        second.rotate(domains.select(&[2; 48]).unwrap()).unwrap();
        assert!(second.decrypt(&old).is_none());
        assert!(first.decrypt(&old).is_some());
        second.rotate(domains.select(&[1; 48]).unwrap()).unwrap();
        assert!(second.decrypt(&old).is_some());
        second.disable();
        assert!(!second.enabled());
        assert!(second.decrypt(&old).is_none());
        assert!(domains.select(&[0; 47]).is_err());
    }
}
