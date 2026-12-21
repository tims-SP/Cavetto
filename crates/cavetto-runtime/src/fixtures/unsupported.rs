//! No ambient filesystem fallback for a host without an L2 directory provider.
use std::{io, path::Path};

pub(super) enum Directory {}

impl Directory {
    pub fn open_selected(_: &Path) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn child(&self, _: &Path) -> io::Result<Self> {
        match *self {}
    }

    pub fn read(&self, _: &str, _: usize) -> io::Result<Vec<u8>> {
        match *self {}
    }

    pub fn publish(&self, _: &str, _: Option<&[u8]>, _: &[u8]) -> io::Result<()> {
        match *self {}
    }
}
