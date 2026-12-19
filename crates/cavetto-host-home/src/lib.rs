//! Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md, docs/specs/capability-and-platform.md (FTR-ECO-002, CTR-APP-ECOSYSTEM-ARCH, CON-FOUNDATION-SLICE)
//! Home owns placement and layout only. Provider widgets and count grants are
//! never serialized into a layout; imported documents cannot create authority.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const CURRENT: &str = "home.json";
pub const PREVIOUS: &str = "home.previous.json";
pub const LIMIT: usize = 20;
pub const MAX_LAYOUT: u64 = 32 * 1024;
pub const VERSION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Provider {
    News,
    Files,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Size {
    Compact,
    Standard,
    Wide,
}

impl Size {
    pub fn next(self) -> Self {
        match self {
            Self::Compact => Self::Standard,
            Self::Standard => Self::Wide,
            Self::Wide => Self::Compact,
        }
    }

    pub fn bounds(self) -> (f32, f32) {
        match self {
            Self::Compact => (276., 152.),
            Self::Standard => (376., 195.),
            Self::Wide => (600., 256.),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub id: u32,
    pub provider: Provider,
    pub contract: u16,
    pub size: Size,
    pub hidden: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub version: u16,
    pub next_id: u32,
    pub placements: Vec<Placement>,
}

impl Default for Layout {
    fn default() -> Self {
        let mut layout = Self {
            version: VERSION,
            next_id: 1,
            placements: vec![],
        };
        for provider in [Provider::Files, Provider::News] {
            layout.add(provider, Size::Standard).unwrap();
        }
        layout
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Edit {
    Add(Provider),
    Duplicate(u32),
    Resize(u32),
    Hide(u32),
    Remove(u32),
    Earlier(u32),
    Later(u32),
}

impl Layout {
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_LAYOUT {
            return Err("Layout exceeds 32 KiB".into());
        }
        let layout: Self =
            serde_json::from_slice(bytes).map_err(|_| "Invalid layout or unsupported fields")?;
        if layout.version != VERSION {
            return Err("Incompatible Home layout version".into());
        }
        if layout.placements.len() > LIMIT || layout.next_id == 0 || layout.next_id == u32::MAX {
            return Err("Invalid placement count or sequence".into());
        }
        let mut seen = BTreeSet::new();
        if layout
            .placements
            .iter()
            .any(|p| p.id == 0 || p.id >= layout.next_id || !seen.insert(p.id))
        {
            return Err("Invalid or duplicate placement identity".into());
        }
        Ok(layout)
    }

    pub fn compatible(&self) -> Result<(), String> {
        if self.placements.iter().any(|p| p.contract != VERSION) {
            return Err("Unsupported widget version. Remove or replace that widget.".into());
        }
        Ok(())
    }

    pub fn add(&mut self, provider: Provider, size: Size) -> Result<(), String> {
        if self.placements.len() >= LIMIT || self.next_id >= u32::MAX - 1 {
            return Err("Cannot add another widget. Home supports up to 20 placements.".into());
        }
        self.placements.push(Placement {
            id: self.next_id,
            provider,
            contract: VERSION,
            size,
            hidden: false,
        });
        self.next_id += 1;
        Ok(())
    }

    pub fn edit(&mut self, action: Edit) -> Result<(), String> {
        let id = match action {
            Edit::Add(provider) => return self.add(provider, Size::Standard),
            Edit::Duplicate(id)
            | Edit::Hide(id)
            | Edit::Resize(id)
            | Edit::Remove(id)
            | Edit::Earlier(id)
            | Edit::Later(id) => id,
        };
        let idx = self
            .placements
            .iter()
            .position(|p| p.id == id)
            .ok_or("Placement was removed")?;
        let p = &mut self.placements[idx];
        match action {
            Edit::Duplicate(_) => {
                let (provider, size) = (p.provider, p.size);
                self.add(provider, size)?;
            }
            Edit::Resize(_) => p.size = p.size.next(),
            Edit::Hide(_) => p.hidden = !p.hidden,
            Edit::Remove(_) => {
                self.placements.remove(idx);
            }
            Edit::Earlier(_) if idx > 0 => self.placements.swap(idx, idx - 1),
            Edit::Later(_) if idx + 1 < self.placements.len() => self.placements.swap(idx, idx + 1),
            _ => {}
        }
        Ok(())
    }

    pub fn export_json(&self) -> Result<Vec<u8>, String> {
        self.compatible()?;
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

pub fn portable_name(name: &str) -> Result<&str, String> {
    if name.starts_with('.')
        || !name.ends_with(".home.json")
        || name.len() > 200
        || name.contains(['/', '\\'])
        || name.chars().any(char::is_control)
    {
        return Err("Choose a visible *.home.json file in the library root.".into());
    }
    Ok(name)
}

/// Recover Home layout without trusting files. Corrupt current falls back to
/// previous, then built-in defaults; callers surface the returned notice.
pub fn restore_with<F>(
    current: Result<Option<Layout>, String>,
    previous: F,
) -> (Layout, String)
where
    F: FnOnce() -> Result<Option<Layout>, String>,
{
    match current {
        Ok(Some(saved)) => (saved, String::new()),
        Ok(None) => (Layout::default(), String::new()),
        Err(_) => match previous() {
            Ok(Some(previous)) => (
                previous,
                "Could not load this layout. Showing the previous one.".into(),
            ),
            _ => (
                Layout::default(),
                "Could not load this layout. Showing the built-in layout.".into(),
            ),
        },
    }
}

/// Validate a save and report whether the prior saved layout is eligible to
/// become the previous-layout backup.
pub fn validate_save(saved: &Layout, draft: &Layout) -> Result<bool, String> {
    draft.compatible()?;
    Ok(saved.compatible().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_preserves_identity_and_uses_independent_duplicates() {
        let mut layout = Layout::default();
        for change in [
            Edit::Hide(1),
            Edit::Resize(1),
            Edit::Duplicate(1),
            Edit::Earlier(3),
            Edit::Later(1),
        ] {
            layout.edit(change).unwrap();
        }
        let copy = &layout.placements[0];
        assert_eq!(
            (copy.id, copy.provider, copy.size, copy.hidden),
            (3, Provider::Files, Size::Wide, false)
        );
        assert!(layout.placements[1].hidden);
        layout.edit(Edit::Remove(3)).unwrap();
        assert!(layout.edit(Edit::Resize(3)).is_err());
        layout.edit(Edit::Add(Provider::News)).unwrap();
        assert_eq!(layout.placements.last().unwrap().id, 4);
        for _ in layout.placements.len()..LIMIT {
            layout.edit(Edit::Duplicate(1)).unwrap();
        }
        assert!(layout.edit(Edit::Duplicate(1)).is_err());
        assert_eq!(layout.placements.len(), LIMIT);
        assert_eq!(Size::Compact.bounds(), (276., 152.));
    }

    #[test]
    fn untrusted_layout_cannot_supply_grants_or_conflicting_identities() {
        let valid = serde_json::to_value(Layout::default()).unwrap();
        for (ptr, value) in [
            ("/version", 2),
            ("/next_id", 2),
            ("/placements/0/id", 0),
            ("/placements/0/id", 2),
        ] {
            let mut bad = valid.clone();
            *bad.pointer_mut(ptr).unwrap() = value.into();
            assert!(Layout::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
        }
        let mut bad = valid;
        bad["placements"][1]["count_grant"] = true.into();
        assert!(Layout::decode(&serde_json::to_vec(&bad).unwrap()).is_err());
        let mut too_many = Layout {
            next_id: 100,
            ..Layout::default()
        };
        for id in 3..=LIMIT as u32 + 1 {
            too_many.placements.push(Placement {
                id,
                ..too_many.placements[0].clone()
            });
        }
        assert!(Layout::decode(&serde_json::to_vec(&too_many).unwrap()).is_err());
        assert!(Layout::decode(&vec![b' '; MAX_LAYOUT as usize + 1]).is_err());
    }

    #[test]
    fn unknown_widget_version_is_repairable_locally_and_rejected_on_export() {
        let mut future = Layout::default();
        future.placements[0].contract = VERSION + 1;
        assert!(future.compatible().is_err());
        assert!(future.export_json().is_err());
        let decoded = Layout::decode(&serde_json::to_vec(&future).unwrap()).unwrap();
        assert_eq!(decoded, future);
        let mut editable = future.clone();
        editable.edit(Edit::Remove(1)).unwrap();
        assert!(!validate_save(&future, &editable).unwrap());
        assert!(editable.export_json().is_ok());
    }

    #[test]
    fn fallback_preserves_previous_and_never_saves_invalid_drafts() {
        let mut first = Layout::default();
        first.edit(Edit::Hide(1)).unwrap();
        let mut next = first.clone();
        next.edit(Edit::Resize(2)).unwrap();
        assert!(validate_save(&first, &next).unwrap());
        let mut incompatible = next.clone();
        incompatible.placements[0].contract = 0;
        assert!(validate_save(&next, &incompatible).is_err());
        let (restored, notice) = restore_with(Err("corrupt".into()), || Ok(Some(first.clone())));
        assert_eq!(restored, first);
        assert!(!notice.is_empty());
        let (fallback, notice) = restore_with(Err("corrupt".into()), || Err("bad".into()));
        assert_eq!(fallback, Layout::default());
        assert!(!notice.is_empty());
        assert!(restore_with(Ok(Some(next.clone())), || panic!()).0 == next);
    }

    #[test]
    fn portable_names_reject_escape_and_hidden_paths() {
        for bad in [
            "../bad.home.json",
            ".private.home.json",
            "/bad.home.json",
            "bad.json",
            "bad\\bad.home.json",
        ] {
            assert!(portable_name(bad).is_err());
        }
        assert_eq!(portable_name("good.home.json").unwrap(), "good.home.json");
    }
}
