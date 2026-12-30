//! DT4.1–DT4.3: SourceMap v3 VLQ Decoder & Solid 2.0 Component / Source <-> Scene Lookup.

mod project;

use base64::Engine as _;
use cavetto_scene_mutation::{contract::BoundsRect, Scene};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalLocation {
    pub source_file: String,
    pub line: u32,   // 1-based
    pub column: u32, // 0-based
    pub name: Option<String>,
}

#[derive(Debug, Clone)]
struct MappingSegment {
    gen_col: u32,
    source_idx: Option<usize>,
    orig_line: u32, // 0-based internally
    orig_col: u32,
    name_idx: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct ParsedSourceMap {
    pub code_revision: String,
    pub artifact_digest: Option<String>,
    pub sources: Vec<String>,
    pub names: Vec<String>,
    lines: Vec<Vec<MappingSegment>>,
}

/// Bound external maps before JSON allocation or expansion of shared prefixes.
pub const MAP_BYTES: usize = 16 << 20;
const MAX_LINES: usize = 262_144;
const MAX_SEGMENTS: usize = 1_048_576;
const MAX_ENTRIES: usize = 131_072;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMap {
    version: u32,
    source_root: Option<String>,
    #[serde(deserialize_with = "strings")]
    sources: Vec<String>,
    #[serde(default, deserialize_with = "strings")]
    names: Vec<String>,
    mappings: String,
}

// Ignore sourcesContent and extension fields without allocating a JSON tree.
// A small input containing millions of empty names must stay small in memory.
fn strings<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Vec<String>, D::Error> {
    struct Strings;
    impl<'de> serde::de::Visitor<'de> for Strings {
        type Value = Vec<String>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of source map strings")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut values = Vec::new();
            while let Some(value) = seq.next_element::<String>()? {
                if values.len() == MAX_ENTRIES || value.len() > 4096 {
                    return Err(serde::de::Error::custom(
                        "source map string table exceeds limit",
                    ));
                }
                values.push(value);
            }
            Ok(values)
        }
    }
    decoder.deserialize_seq(Strings)
}

fn decode_vlq_char(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_vlq(input: &[u8], idx: &mut usize) -> Option<i64> {
    let mut result: i64 = 0;
    let mut shift: u32 = 0;
    loop {
        if *idx >= input.len() {
            return None;
        }
        let digit = decode_vlq_char(input[*idx])? as i64;
        *idx += 1;
        let continuation = (digit & 32) != 0;
        result |= (digit & 31) << shift;
        shift += 5;
        if !continuation {
            break;
        }
        if shift > 35 {
            return None;
        }
    }
    let negative = (result & 1) == 1;
    let shifted = result >> 1;
    Some(if negative { -shifted } else { shifted })
}

impl ParsedSourceMap {
    pub fn parse_json(
        raw_json: &str,
        code_revision: impl Into<String>,
        artifact_digest: Option<String>,
    ) -> Result<Self, String> {
        if raw_json.len() > MAP_BYTES {
            return Err("Source map exceeds the 16 MiB limit".into());
        }
        let RawMap {
            version,
            source_root,
            mut sources,
            names,
            mappings,
        } = serde_json::from_str(raw_json).map_err(|e| format!("parse sourcemap json: {e}"))?;
        if version != 3 {
            return Err(format!(
                "unsupported sourcemap version {version} (expected 3)"
            ));
        }
        if let Some(root) = source_root.filter(|root| !root.is_empty()) {
            let sep = if root.ends_with('/') { "" } else { "/" };
            let mut remaining = MAP_BYTES;
            for path in &mut sources {
                let len = root.len() + sep.len() + path.len();
                if len > 4096 || len > remaining {
                    return Err("expanded source map paths exceed limit".into());
                }
                remaining -= len;
                *path = format!("{root}{sep}{path}");
            }
        }

        let mut segments = 0;
        let mut prev_src: i64 = 0;
        let mut prev_orig_line: i64 = 0;
        let mut prev_orig_col: i64 = 0;
        let mut prev_name: i64 = 0;
        let mut lines = Vec::new();

        for line_str in mappings.split(';') {
            if lines.len() == MAX_LINES {
                return Err("too many generated source map lines".into());
            }
            let mut gen_col: i64 = 0;
            let mut segs = Vec::new();
            if !line_str.is_empty() {
                for seg_str in line_str.split(',') {
                    segments += 1;
                    if segments > MAX_SEGMENTS {
                        return Err("too many source map segments".into());
                    }
                    let bytes = seg_str.as_bytes();
                    let mut pos = 0;
                    let dc = decode_vlq(bytes, &mut pos)
                        .ok_or_else(|| "invalid VLQ gen_col in sourcemap".to_string())?;
                    gen_col += dc;
                    let generated =
                        u32::try_from(gen_col).map_err(|_| "invalid generated column")?;
                    if pos == bytes.len() {
                        // An explicit unmapped span ends the preceding association.
                        segs.push(MappingSegment {
                            gen_col: generated,
                            source_idx: None,
                            orig_line: 0,
                            orig_col: 0,
                            name_idx: None,
                        });
                        continue;
                    }
                    let ds = decode_vlq(bytes, &mut pos)
                        .ok_or_else(|| "invalid VLQ source index".to_string())?;
                    let dl = decode_vlq(bytes, &mut pos)
                        .ok_or_else(|| "invalid VLQ orig line".to_string())?;
                    let dcol = decode_vlq(bytes, &mut pos)
                        .ok_or_else(|| "invalid VLQ orig col".to_string())?;
                    prev_src += ds;
                    prev_orig_line += dl;
                    prev_orig_col += dcol;
                    let name_idx = if pos < bytes.len() {
                        let dn = decode_vlq(bytes, &mut pos)
                            .ok_or_else(|| "invalid VLQ name index".to_string())?;
                        prev_name += dn;
                        let name = usize::try_from(prev_name).map_err(|_| "invalid name index")?;
                        if pos != bytes.len() || name >= names.len() {
                            return Err("invalid source map name or trailing segment fields".into());
                        }
                        Some(name)
                    } else {
                        None
                    };
                    let source = usize::try_from(prev_src).map_err(|_| "invalid source index")?;
                    if source >= sources.len() || prev_orig_line >= i64::from(u32::MAX) {
                        return Err("invalid source map reference".into());
                    }
                    segs.push(MappingSegment {
                        gen_col: generated,
                        source_idx: Some(source),
                        orig_line: u32::try_from(prev_orig_line)
                            .map_err(|_| "invalid source line")?,
                        orig_col: u32::try_from(prev_orig_col)
                            .map_err(|_| "invalid source column")?,
                        name_idx,
                    });
                }
                segs.sort_by_key(|segment| segment.gen_col);
            }
            lines.push(segs);
        }

        Ok(Self {
            code_revision: code_revision.into(),
            artifact_digest,
            sources,
            names,
            lines,
        })
    }

    pub fn extract_inline_from_js(
        js: &str,
        code_revision: impl Into<String>,
        artifact_digest: Option<String>,
    ) -> Result<Option<Self>, String> {
        let marker = "sourceMappingURL=data:application/json;base64,";
        let Some(pos) = js.rfind(marker) else {
            return Ok(None);
        };
        let rest = &js[pos + marker.len()..];
        let b64 = rest.lines().next().unwrap_or("").trim();
        if b64.len() > MAP_BYTES.div_ceil(3) * 4 {
            return Err("inline source map exceeds the 16 MiB limit".into());
        }
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("decode inline sourcemap base64: {e}"))?;
        let raw_json =
            String::from_utf8(decoded).map_err(|e| format!("inline sourcemap utf8: {e}"))?;
        Ok(Some(Self::parse_json(
            &raw_json,
            code_revision,
            artifact_digest,
        )?))
    }

    /// Resolve 1-based generated line & 0-based generated column to original source coordinates.
    pub fn resolve(&self, gen_line_1based: u32, gen_col_0based: u32) -> Option<OriginalLocation> {
        let line_idx = gen_line_1based.checked_sub(1)? as usize;
        let segs = self.lines.get(line_idx)?;
        let i = segs.partition_point(|segment| segment.gen_col <= gen_col_0based);
        let chosen = segs.get(i.checked_sub(1)?)?;
        let src = self.sources.get(chosen.source_idx?)?.clone();
        let name = chosen.name_idx.and_then(|ni| self.names.get(ni).cloned());
        Some(OriginalLocation {
            source_file: src,
            line: chosen.orig_line + 1,
            column: chosen.orig_col,
            name,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentOwnershipEntry {
    pub instance_id: String,
    pub component_name: String,
    pub parent_instance_id: Option<String>,
    pub node_ids: Vec<u64>,
    #[serde(default)]
    pub generated_line: Option<u32>,
    #[serde(default)]
    pub generated_column: Option<u32>,
    #[serde(default)]
    pub source_file: Option<String>,
    #[serde(default)]
    pub source_line: Option<u32>,
    #[serde(default)]
    pub source_column: Option<u32>,
}

struct RegistryInner {
    sourcemap: Option<ParsedSourceMap>,
    components: Vec<ComponentOwnershipEntry>,
    index: OwnershipIndex,
    ownership: Option<OwnershipBinding>,
}

// Explicit mappings belong to the caller until the map changes. Maps read
// from a live VM describe exactly one immutable Scene, even within a single
// code revision. Scene::clone shares the data without copying its nodes.
enum OwnershipBinding {
    Supplied(String),
    Observed(Scene),
}

// Component IDs are local to one VM generation. Build the links once, from
// one ownership snapshot. An ambiguous parent must not join unrelated trees.
#[derive(Default)]
struct OwnershipIndex {
    direct: BTreeMap<u64, Vec<usize>>,
    parents: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
}

enum Direction {
    Ancestors,
    Descendants,
}

impl OwnershipIndex {
    fn new(entries: &[ComponentOwnershipEntry]) -> Self {
        let mut ids = BTreeMap::new();
        let mut direct = BTreeMap::<_, Vec<_>>::new();
        for (index, entry) in entries.iter().enumerate() {
            if !entry.instance_id.is_empty() {
                ids.entry(&entry.instance_id)
                    .and_modify(|found| *found = None)
                    .or_insert(Some(index));
            }
            for id in &entry.node_ids {
                direct.entry(*id).or_default().push(index);
            }
        }
        let mut parents = vec![None; entries.len()];
        let mut children = vec![Vec::new(); entries.len()];
        for (index, entry) in entries.iter().enumerate() {
            let Some(parent_id) = &entry.parent_instance_id else {
                continue;
            };
            if let Some(&Some(parent)) = ids.get(parent_id) {
                parents[index] = Some(parent);
                children[parent].push(index);
            }
        }
        Self {
            direct,
            parents,
            children,
        }
    }

    /// Breadth first so that direct owners precede wrappers, even if several
    /// components own a node. Untrusted loops or deep chains cannot recurse.
    fn walk(
        &self,
        seeds: impl IntoIterator<Item = usize>,
        direction: Direction,
        visible: impl Fn(usize) -> bool,
    ) -> Vec<usize> {
        let mut seen = BTreeSet::new();
        let mut result: Vec<_> = seeds
            .into_iter()
            .filter(|&i| seen.insert(i) && visible(i))
            .collect();
        let mut start = 0;
        for _ in 0..128 {
            let end = result.len();
            if start == end {
                break;
            }
            for cursor in start..end {
                let i = result[cursor];
                let next = match direction {
                    Direction::Ancestors => self.parents[i].as_slice(),
                    Direction::Descendants => self.children[i].as_slice(),
                };
                result.extend(
                    next.iter()
                        .copied()
                        .filter(|&item| seen.insert(item) && visible(item)),
                );
            }
            start = end;
        }
        result
    }
}

/// The owning VM can describe its own attached nodes, including disabled
/// controls, but not another application's mounted surface or detached JSX.
fn mounted_nodes(scene: &Scene) -> BTreeSet<u64> {
    let mut nodes = BTreeSet::new();
    let Some(root) = scene.root_id() else {
        return nodes;
    };
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        if !scene.same_surface(id, root) || !nodes.insert(id) {
            continue;
        }
        if let Some(node) = scene.node(id) {
            pending.extend(&node.children);
        }
    }
    nodes
}

impl RegistryInner {
    fn stale(&self, revision: &str, scene: &Scene) -> bool {
        self.sourcemap
            .as_ref()
            .is_some_and(|sm| sm.code_revision != revision)
            || match &self.ownership {
                Some(OwnershipBinding::Supplied(r)) => r != revision,
                Some(OwnershipBinding::Observed(previous)) => !previous.same_snapshot(scene),
                None => false,
            }
    }

    fn needs_ownership(&self, revision: &str, scene: &Scene) -> bool {
        self.sourcemap
            .as_ref()
            .is_some_and(|map| map.code_revision == revision)
            && match &self.ownership {
                None => true,
                Some(OwnershipBinding::Supplied(_)) => false,
                Some(OwnershipBinding::Observed(previous)) => !previous.same_snapshot(scene),
            }
    }

    // A wrapper can create no nodes of its own. Detached nodes share their
    // old surface namespace but must not connect two mounted components.
    fn visible(&self, i: usize, mounted: &BTreeSet<u64>) -> bool {
        let ids = &self.components[i].node_ids;
        ids.is_empty() || ids.iter().any(|id| mounted.contains(id))
    }

    fn mounted_entry(&self, i: usize, mounted: &BTreeSet<u64>) -> ComponentOwnershipEntry {
        let mut entry = self.components[i].clone();
        entry.node_ids.retain(|id| mounted.contains(id));
        if self.index.parents[i].is_some_and(|parent| !self.visible(parent, mounted)) {
            entry.parent_instance_id = None;
        }
        entry
    }
}

pub struct SourceLookupRegistry {
    inner: Mutex<RegistryInner>,
}

impl Default for SourceLookupRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// Source-map paths are display metadata, not authority to open a file. Keep
// their original spelling: only an entire trailing path segment may match.
fn source_file_matches(path: &str, query: &str) -> bool {
    !query.is_empty()
        && (path == query
            || path
                .strip_suffix(query)
                .is_some_and(|prefix| prefix.ends_with('/') || prefix.ends_with('\\')))
}

impl SourceLookupRegistry {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(RegistryInner {
                sourcemap: None,
                components: Vec::new(),
                index: OwnershipIndex::default(),
                ownership: None,
            }),
        }
    }

    pub fn load_sourcemap(
        &self,
        raw_json: &str,
        code_revision: &str,
        artifact_digest: Option<String>,
    ) -> Result<Value, String> {
        let parsed = ParsedSourceMap::parse_json(raw_json, code_revision, artifact_digest.clone())?;
        let summary = json!({
            "loaded": true,
            "codeRevision": parsed.code_revision,
            "artifactDigest": parsed.artifact_digest,
            "sourceCount": parsed.sources.len(),
            "sources": parsed.sources,
            "mappedLines": parsed.lines.len(),
        });
        self.replace_for_generation(Some(parsed));
        Ok(summary)
    }

    pub fn clear_sourcemap(&self) {
        self.replace_for_generation(None);
    }

    /// Switch mappings and discard ownership entries from the previous generation
    /// while holding one lock. Parse candidates before authorizing a reload.
    pub fn replace_for_generation(&self, map: Option<ParsedSourceMap>) {
        let mut g = self.inner.lock();
        g.sourcemap = map;
        g.components.clear();
        g.index = OwnershipIndex::default();
        g.ownership = None;
    }

    pub(crate) fn needs_ownership(&self, revision: &str, scene: &Scene) -> bool {
        self.inner.lock().needs_ownership(revision, scene)
    }

    pub fn sync_ownership(&self, revision: &str, entries: Vec<ComponentOwnershipEntry>) {
        let mut g = self.inner.lock();
        if g.sourcemap
            .as_ref()
            .is_some_and(|map| map.code_revision != revision)
        {
            return;
        }
        Self::store(
            &mut g,
            OwnershipBinding::Supplied(revision.to_owned()),
            entries,
        );
    }

    pub(crate) fn sync_observed(
        &self,
        revision: &str,
        scene: &Scene,
        entries: Vec<ComponentOwnershipEntry>,
    ) {
        let mut g = self.inner.lock();
        if g.needs_ownership(revision, scene) {
            Self::store(&mut g, OwnershipBinding::Observed(scene.clone()), entries);
        }
    }

    fn store(
        g: &mut RegistryInner,
        binding: OwnershipBinding,
        entries: Vec<ComponentOwnershipEntry>,
    ) {
        let mut resolved_entries = Vec::with_capacity(entries.len());
        for mut e in entries {
            if e.source_file.is_none() {
                if let (Some(sm), Some(gl)) = (&g.sourcemap, e.generated_line) {
                    if let Some(loc) = sm.resolve(gl, e.generated_column.unwrap_or(0)) {
                        e.source_file = Some(loc.source_file);
                        e.source_line = Some(loc.line);
                        e.source_column = Some(loc.column);
                    }
                }
            }
            resolved_entries.push(e);
        }
        g.index = OwnershipIndex::new(&resolved_entries);
        g.components = resolved_entries;
        g.ownership = Some(binding);
    }

    pub fn lookup_by_node(
        &self,
        active_code_revision: &str,
        scene: &Scene,
        bounds: &BTreeMap<u64, BoundsRect>,
        node_id: Option<u64>,
        public_id: Option<&str>,
    ) -> Value {
        let mounted = mounted_nodes(scene);
        let target_ids: Vec<u64> = if let Some(nid) = node_id {
            if mounted.contains(&nid) {
                vec![nid]
            } else {
                vec![]
            }
        } else if let Some(pid) = public_id {
            scene
                .nodes()
                .iter()
                .filter(|(id, _)| mounted.contains(id))
                .filter_map(|(&id, n)| {
                    if cavetto_scene_mutation::contract::extract_public_id(&n.attrs).as_deref()
                        == Some(pid)
                    {
                        Some(id)
                    } else {
                        None
                    }
                })
                .collect()
        } else {
            vec![]
        };

        if target_ids.is_empty() {
            return json!({
                "status": "unavailable",
                "reason": "NODE_NOT_FOUND",
                "matches": [],
            });
        }

        let g = self.inner.lock();
        let stale = g.stale(active_code_revision, scene);

        if g.components.is_empty() && g.sourcemap.is_none() {
            return json!({
                "status": "unavailable",
                "reason": "NO_SOURCEMAP_OR_COMPONENT_OWNERSHIP",
                "activeCodeRevision": active_code_revision,
                "nodeIds": target_ids,
                "matches": [],
            });
        }

        let mut matches = Vec::new();
        for nid in &target_ids {
            let direct = g.index.direct.get(nid).filter(|_| !stale);
            let comps: Vec<_> = g
                .index
                .walk(
                    direct.into_iter().flatten().copied(),
                    Direction::Ancestors,
                    |i| g.visible(i, &mounted),
                )
                .into_iter()
                .map(|i| g.mounted_entry(i, &mounted))
                .collect();
            let node = scene.node(*nid);
            let node_pub =
                node.and_then(|n| cavetto_scene_mutation::contract::extract_public_id(&n.attrs));
            let node_tag = node.map(|n| n.name.clone());
            matches.push(json!({
                "nodeId": nid,
                "publicId": node_pub,
                "tag": node_tag,
                "bounds": bounds.get(nid),
                "projectSource": project::nearest(&comps),
                "components": comps,
            }));
        }

        json!({
            "status": if stale { "stale" } else { "resolved" },
            "stale": stale,
            "activeCodeRevision": active_code_revision,
            "sourcemapRevision": g.sourcemap.as_ref().map(|s| s.code_revision.clone()),
            "sceneRevision": scene.revision(),
            "matches": matches,
        })
    }

    pub fn lookup_by_source(
        &self,
        active_code_revision: &str,
        scene: &Scene,
        bounds: &BTreeMap<u64, BoundsRect>,
        source_file_query: &str,
        line_filter: Option<u32>,
    ) -> Value {
        let mounted = mounted_nodes(scene);
        let g = self.inner.lock();
        let stale = g.stale(active_code_revision, scene);

        let matching: Vec<_> = g
            .components
            .iter()
            .enumerate()
            .filter(|(i, c)| {
                let file_ok = c
                    .source_file
                    .as_deref()
                    .map(|f| source_file_matches(f, source_file_query))
                    .unwrap_or(false);
                let line_ok = line_filter
                    .map(|lf| c.source_line == Some(lf))
                    .unwrap_or(true);
                !stale && file_ok && line_ok && g.visible(*i, &mounted)
            })
            .map(|(i, _)| i)
            .collect();

        let mut produced_nodes = Vec::new();
        let mut seen = BTreeSet::new();
        for i in g
            .index
            .walk(matching.iter().copied(), Direction::Descendants, |i| {
                g.visible(i, &mounted)
            })
        {
            for &nid in &g.components[i].node_ids {
                if mounted.contains(&nid) && seen.insert(nid) {
                    if let Some(n) = scene.node(nid) {
                        produced_nodes.push(json!({
                            "nodeId": nid,
                            "publicId": cavetto_scene_mutation::contract::extract_public_id(&n.attrs),
                            "tag": n.name,
                            "bounds": bounds.get(&nid),
                        }));
                    }
                }
            }
        }

        json!({
            "status": if stale { "stale" } else if matching.is_empty() { "unavailable" } else { "resolved" },
            "stale": stale,
            "activeCodeRevision": active_code_revision,
            "sourceQuery": source_file_query,
            "line": line_filter,
            "instances": matching.iter().map(|&i| g.mounted_entry(i, &mounted)).collect::<Vec<_>>(),
            "sceneNodes": produced_nodes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn component(
        id: &str,
        parent: Option<&str>,
        nodes: &[u64],
        line: u32,
    ) -> ComponentOwnershipEntry {
        ComponentOwnershipEntry {
            instance_id: id.into(),
            component_name: id.into(),
            parent_instance_id: parent.map(str::to_owned),
            node_ids: nodes.into(),
            generated_line: None,
            generated_column: None,
            source_file: Some("src/main.tsx".into()),
            source_line: Some(line),
            source_column: Some(1),
        }
    }

    #[test]
    fn nested_source_lookup_keeps_direct_order_and_filters_other_surfaces() {
        let mut shell = Scene::default();
        shell
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "row", ""]),
                json!(["attr", 2, "id", "zoom"]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "column", ""]),
                json!(["attr", 3, "id", "slot"]),
                json!(["insert", 1, 3, null]),
                json!(["create", 4, "element", "button", ""]),
            ])
            .unwrap();
        let mut app = Scene::default();
        app.apply_batch(&[
            json!(["create", 1, "fragment", "", ""]),
            json!(["create", 2, "element", "button", ""]),
            json!(["attr", 2, "id", "zoom"]),
            json!(["insert", 1, 2, null]),
        ])
        .unwrap();
        let scene = shell.mount_surfaces(&[("slot", &app, 5)], 8).unwrap();
        let other = (5u64 << 32) | 2;
        let bounds = BTreeMap::new();
        let reg = SourceLookupRegistry::new();
        reg.sync_ownership(
            "v1",
            vec![
                component("Slider", Some("Provider"), &[3], 24),
                component("Provider", None, &[other], 91),
                component("Show", Some("Slider"), &[2, 4, other], 51),
                component("Track", Some("Show"), &[2], 58),
            ],
        );
        let by_node = reg.lookup_by_node("v1", &scene, &bounds, None, Some("zoom"));
        let matches = by_node["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 1);
        let owners = matches[0]["components"].as_array().unwrap();
        assert_eq!(
            matches[0]["projectSource"],
            json!({"path":"src/main.tsx","line":51,"ownerIndex":0})
        );
        assert_eq!(owners.len(), 3);
        assert_eq!(owners[0]["component_name"], "Show");
        assert_eq!(owners[0]["node_ids"], json!([2]));
        assert_eq!(owners[1]["component_name"], "Track");
        assert_eq!(owners[2]["component_name"], "Slider");
        assert_eq!(owners[2]["parent_instance_id"], Value::Null);
        let foreign = reg.lookup_by_source("v1", &scene, &bounds, "main.tsx", Some(91));
        assert_eq!(foreign["status"], "unavailable");
        assert_eq!(foreign["sceneNodes"], json!([]));
        for id in [other, 4] {
            assert_eq!(
                reg.lookup_by_node("v1", &scene, &bounds, Some(id), None)["reason"],
                "NODE_NOT_FOUND"
            );
        }
        let reverse = reg.lookup_by_source("v1", &scene, &bounds, "main.tsx", Some(24));
        assert_eq!(reverse["instances"].as_array().unwrap().len(), 1);
        assert_eq!(reverse["sceneNodes"].as_array().unwrap().len(), 2);
        assert_eq!(reverse["sceneNodes"][0]["nodeId"], 3);
        assert_eq!(reverse["sceneNodes"][1]["nodeId"], 2);
        let stale = reg.lookup_by_node("v2", &scene, &bounds, Some(2), None);
        assert_eq!(stale["matches"][0]["components"], json!([]));
        let reverse = reg.lookup_by_source("v2", &scene, &bounds, "main.tsx", Some(24));
        assert_eq!(reverse["status"], "stale");
        assert_eq!(reverse["instances"], json!([]));
        assert_eq!(reverse["sceneNodes"], json!([]));
        reg.replace_for_generation(None);
        assert_eq!(
            reg.lookup_by_node("v1", &scene, &bounds, Some(2), None)["status"],
            "unavailable"
        );
    }

    #[test]
    fn supplied_ownership_only_resolves_mounted_instances_after_a_remount() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[json!(["create", 1, "fragment", "", ""])])
            .unwrap();
        let registry = SourceLookupRegistry::new();
        let bounds = BTreeMap::new();
        // A supplied table remains in force across scene updates. Each instance
        // has the same source line and public id but a distinct scene node.
        registry.sync_ownership(
            "v1",
            vec![
                component("Wrapper", None, &[], 5),
                component("First", Some("Wrapper"), &[2], 24),
                component("Second", Some("Wrapper"), &[3], 24),
                component("Third", Some("Wrapper"), &[4], 24),
            ],
        );
        for (id, name) in [(2, "First"), (3, "Second"), (4, "Third")] {
            scene
                .apply_batch(&[
                    json!(["create", id, "element", "button", ""]),
                    json!(["attr", id, "id", "close"]),
                    json!(["insert", 1, id, null]),
                ])
                .unwrap();
            let reverse = registry.lookup_by_source("v1", &scene, &bounds, "main.tsx", Some(24));
            assert_eq!(reverse["status"], "resolved");
            assert_eq!(reverse["instances"].as_array().unwrap().len(), 1);
            assert_eq!(reverse["instances"][0]["instance_id"], name);
            assert_eq!(reverse["sceneNodes"].as_array().unwrap().len(), 1);
            assert_eq!(reverse["sceneNodes"][0]["nodeId"], id);
            let direct = registry.lookup_by_node("v1", &scene, &bounds, None, Some("close"));
            let owners = direct["matches"][0]["components"].as_array().unwrap();
            assert_eq!(owners.len(), 2);
            assert_eq!(owners[0]["component_name"], name);
            assert_eq!(owners[1]["component_name"], "Wrapper");

            scene.apply_batch(&[json!(["remove", 1, id])]).unwrap();
            let hidden = registry.lookup_by_source("v1", &scene, &bounds, "main.tsx", Some(24));
            assert_eq!(hidden["status"], "unavailable");
            assert_eq!(hidden["instances"], json!([]));
            assert_eq!(hidden["sceneNodes"], json!([]));
            let old = registry.lookup_by_node("v1", &scene, &bounds, Some(id), None);
            assert_eq!(old["reason"], "NODE_NOT_FOUND");
        }
    }

    #[test]
    fn detached_parent_cannot_link_a_live_node_to_an_unrelated_ancestor() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "column", ""]),
            ])
            .unwrap();
        let registry = SourceLookupRegistry::new();
        registry.sync_ownership(
            "v1",
            vec![
                component("Ancestor", None, &[1], 6),
                component("Detached", Some("Ancestor"), &[3], 12),
                component("Visible", Some("Detached"), &[2], 18),
            ],
        );
        let bounds = BTreeMap::new();
        let direct = registry.lookup_by_node("v1", &scene, &bounds, Some(2), None);
        let owners = direct["matches"][0]["components"].as_array().unwrap();
        assert_eq!(owners.len(), 1);
        assert_eq!(owners[0]["component_name"], "Visible");
        assert_eq!(owners[0]["parent_instance_id"], Value::Null);
        let reverse = registry.lookup_by_source("v1", &scene, &bounds, "main.tsx", Some(6));
        assert_eq!(reverse["sceneNodes"].as_array().unwrap().len(), 1);
        assert_eq!(reverse["sceneNodes"][0]["nodeId"], 1);
    }

    #[test]
    fn source_query_matches_complete_path_segments_not_partial_suffixes() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let mut entry = component("Live", None, &[2], 24);
        entry.source_file = Some("/project/foosrc/domain.tsx".into());
        let registry = SourceLookupRegistry::new();
        registry.sync_ownership("rev", vec![entry]);
        let bounds = BTreeMap::new();
        for query in ["src/domain.tsx", "main.tsx", "", "domain.tsx/"] {
            let result = registry.lookup_by_source("rev", &scene, &bounds, query, Some(24));
            assert_eq!(
                result["instances"],
                json!([]),
                "partial path must not match: {query:?}"
            );
            assert_eq!(result["sceneNodes"], json!([]));
        }
        for query in [
            "domain.tsx",
            "foosrc/domain.tsx",
            "/project/foosrc/domain.tsx",
        ] {
            let result = registry.lookup_by_source("rev", &scene, &bounds, query, Some(24));
            assert_eq!(
                result["instances"].as_array().unwrap().len(),
                1,
                "whole path segments: {query:?}"
            );
        }
        assert_eq!(
            registry.lookup_by_source("rev", &scene, &bounds, "domain.tsx", Some(25))["instances"],
            json!([])
        );
        assert_eq!(
            registry.lookup_by_source("next", &scene, &bounds, "domain.tsx", Some(24))["status"],
            "stale"
        );
    }

    #[test]
    fn source_path_matching_keeps_literal_slashes_urls_case_and_parent_segments() {
        for (path, query, expected) in [
            ("/work/src/main.tsx", "src/main.tsx", true),
            ("/work/foosrc/main.tsx", "src/main.tsx", false),
            ("/work/domain.tsx", "main.tsx", false),
            (r"C:\work\src\main.tsx", r"src\main.tsx", true),
            (r"C:\work\foosrc\main.tsx", r"src\main.tsx", false),
            (r"C:\work\src\main.tsx", "src/main.tsx", false),
            ("file:///work/src/main.tsx", "src/main.tsx", true),
            (
                "file:///work/src/main.tsx",
                "file:///work/src/main.tsx",
                true,
            ),
            ("src/a%2Fb.tsx", "a/b.tsx", false),
            ("src/Main.tsx", "main.tsx", false),
            ("src/./main.tsx", "src/main.tsx", false),
            ("src/nested/../main.tsx", "src/main.tsx", false),
            ("/work/src/main.tsx", "/work/src/main.tsx", true),
            ("/other/work/src/main.tsx", "/work/src/main.tsx", false),
            ("src/main.tsx/extra", "main.tsx", false),
            ("src/main.tsx", "", false),
            ("", "", false),
        ] {
            assert_eq!(
                source_file_matches(path, query),
                expected,
                "{path:?} / {query:?}"
            );
        }
    }

    #[test]
    fn basename_query_keeps_all_full_source_candidates() {
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["insert", 1, 2, null]),
                json!(["create", 3, "element", "button", ""]),
                json!(["insert", 1, 3, null]),
            ])
            .unwrap();
        let mut first = component("First", None, &[2], 24);
        first.source_file = Some("src/one/main.tsx".into());
        let mut second = component("Second", None, &[3], 24);
        second.source_file = Some("src/two/main.tsx".into());
        let registry = SourceLookupRegistry::new();
        registry.sync_ownership("rev", vec![first, second]);
        let bounds = BTreeMap::new();
        let candidates = registry.lookup_by_source("rev", &scene, &bounds, "main.tsx", Some(24));
        assert_eq!(candidates["sourceQuery"], "main.tsx");
        assert_eq!(candidates["instances"].as_array().unwrap().len(), 2);
        assert_eq!(
            candidates["instances"][0]["source_file"],
            "src/one/main.tsx"
        );
        assert_eq!(
            candidates["instances"][1]["source_file"],
            "src/two/main.tsx"
        );
        let exact = registry.lookup_by_source("rev", &scene, &bounds, "src/one/main.tsx", Some(24));
        assert_eq!(exact["instances"].as_array().unwrap().len(), 1);
        assert_eq!(exact["instances"][0]["source_file"], "src/one/main.tsx");
        assert_eq!(
            registry.lookup_by_source("rev", &scene, &bounds, "ne/main.tsx", Some(24))["instances"],
            json!([])
        );
    }

    #[test]
    fn ownership_limits_cycles_ambiguous_links_and_depth_in_both_directions() {
        let index = OwnershipIndex::new(&[
            component("A", Some("B"), &[1], 1),
            component("B", Some("A"), &[], 2),
            component("C", Some("D"), &[], 3),
            component("D", None, &[], 4),
            component("D", None, &[], 5),
        ]);
        assert_eq!(index.walk([0], Direction::Ancestors, |_| true), [0, 1]);
        assert_eq!(index.walk([0], Direction::Descendants, |_| true), [0, 1]);
        assert_eq!(index.walk([2], Direction::Ancestors, |_| true), [2]);
        assert_eq!(index.walk([3], Direction::Descendants, |_| true), [3]);
        let chain: Vec<_> = (1..=1000)
            .map(|i| component(&i.to_string(), Some(&(i - 1).to_string()), &[], i))
            .collect();
        let index = OwnershipIndex::new(&chain);
        assert_eq!(index.walk([999], Direction::Ancestors, |_| true).len(), 129);
        assert_eq!(index.walk([0], Direction::Descendants, |_| true).len(), 129);
    }

    #[test]
    fn does_not_invent_locations_before_or_between_mappings() {
        let map = json!({
            "version": 3, "sourceRoot": "src", "sources": ["note.tsx"],
            "mappings": "IAAA,E,EAAC,A,AAAA;AAAD"
        });
        let parsed = ParsedSourceMap::parse_json(&map.to_string(), "current", None).unwrap();
        assert!(parsed.resolve(1, 3).is_none());
        assert_eq!(parsed.resolve(1, 4).unwrap().source_file, "src/note.tsx");
        assert!(parsed.resolve(1, 7).is_none());
        assert_eq!(parsed.resolve(1, 8).unwrap().column, 1);
        assert_eq!(parsed.resolve(2, 0).unwrap().column, 0);
        assert!(parsed.resolve(0, 0).is_none());
    }

    #[test]
    fn rejects_invalid_references_trailing_fields_and_excessive_expansion() {
        for bad in [
            "D",
            "AAAA,",
            "ACAA",
            "AAAD",
            "AAAAA",
            "AAAAAA",
            "AA",
            "AAg/////HAA",
        ] {
            let map = json!({ "version": 3, "sources": ["main"], "mappings": bad });
            assert!(
                ParsedSourceMap::parse_json(&map.to_string(), "rev", None).is_err(),
                "{bad}"
            );
        }
        let mut map = json!({ "version": 3, "sources": [null], "mappings": "AAAA" });
        assert!(ParsedSourceMap::parse_json(&map.to_string(), "rev", None).is_err());
        map["sources"] = json!(vec!["file"; 5000]);
        map["sourceRoot"] = json!("x".repeat(4000));
        assert!(ParsedSourceMap::parse_json(&map.to_string(), "rev", None).is_err());
    }

    #[test]
    fn rejected_maps_preserve_the_live_mapping_and_its_owner_at_the_byte_limit() {
        let mut raw = json!({
            "version": 3, "sources": ["src/汉.tsx"], "mappings": "AAAA"
        })
        .to_string();
        // Trailing whitespace is valid JSON. Only the byte count changes.
        raw.push_str(&" ".repeat((16 << 20) - raw.len()));
        let reg = SourceLookupRegistry::new();
        reg.load_sourcemap(&raw, "live", None).unwrap();
        let owner = ComponentOwnershipEntry {
            generated_line: Some(1),
            source_file: None,
            source_line: None,
            source_column: None,
            ..component("Save", None, &[2], 1)
        };
        reg.sync_ownership("live", vec![owner]);
        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let bounds = BTreeMap::new();
        let lookup = || reg.lookup_by_node("live", &scene, &bounds, Some(2), None);
        let live = lookup();
        assert_eq!(live["status"], "resolved");
        let mounted = &live["matches"][0]["components"][0];
        assert_eq!(mounted["instance_id"], "Save");
        assert_eq!(mounted["source_file"], "src/汉.tsx");
        raw.push(' ');
        for invalid in [raw.as_str(), "{"] {
            assert!(reg.load_sourcemap(invalid, "other", None).is_err());
            assert_eq!(lookup(), live);
        }
    }

    #[test]
    fn sourcemap_vlq_decode_and_bidirectional_lookup() {
        // Minimal valid SourceMap v3 mapping (genLine=1, genCol=0 -> sources[0] line 10 col 2; genCol=14 -> sources[0] line 10 col 16)
        // Encode line 1: "AAUAA,cAAc" -> let's test explicit standard VLQ tokens:
        // Segment 1: genCol=0 (A), src=0 (A), origLine=9 (+9 -> S), origCol=2 (+2 -> E) => "AASE"
        // Segment 2: genCol=+4 (I), src=0 (A), origLine=0 (A), origCol=+4 (I) => "IAAI"
        let sm_json = json!({
            "version": 3,
            "sources": ["apps/solid/App.jsx"],
            "names": ["SettingsButton"],
            "mappings": "AASE,IAAI"
        })
        .to_string();
        let parsed =
            ParsedSourceMap::parse_json(&sm_json, "rev-1", Some("sha256:abc".into())).unwrap();
        let loc1 = parsed.resolve(1, 0).expect("segment 1 resolves");
        assert_eq!(loc1.source_file, "apps/solid/App.jsx");
        assert_eq!(loc1.line, 10);
        assert_eq!(loc1.column, 2);
        let loc2 = parsed.resolve(1, 4).expect("segment 2 resolves");
        assert_eq!(loc2.line, 10);
        assert_eq!(loc2.column, 6);

        let reg = SourceLookupRegistry::new();
        reg.load_sourcemap(&sm_json, "rev-1", None).unwrap();
        reg.sync_ownership(
            "rev-1",
            vec![ComponentOwnershipEntry {
                instance_id: "comp-1".into(),
                component_name: "SettingsButton".into(),
                parent_instance_id: None,
                node_ids: vec![2, 3],
                generated_line: Some(1),
                generated_column: Some(0),
                source_file: None,
                source_line: None,
                source_column: None,
            }],
        );

        let mut scene = Scene::default();
        scene
            .apply_batch(&[
                json!(["create", 1, "fragment", "", ""]),
                json!(["create", 2, "element", "button", ""]),
                json!(["attr", 2, "id", "save-btn"]),
                json!(["insert", 1, 2, null]),
            ])
            .unwrap();
        let bounds = BTreeMap::new();

        let by_node = reg.lookup_by_node("rev-1", &scene, &bounds, None, Some("save-btn"));
        assert_eq!(by_node["status"], "resolved");
        assert_eq!(
            by_node["matches"][0]["components"][0]["source_file"],
            "apps/solid/App.jsx"
        );
        assert_eq!(by_node["matches"][0]["components"][0]["source_line"], 10);

        let by_src = reg.lookup_by_source("rev-1", &scene, &bounds, "App.jsx", Some(10));
        assert_eq!(by_src["status"], "resolved");
        assert_eq!(by_src["sceneNodes"][0]["publicId"], "save-btn");

        // Stale revision detection
        let stale = reg.lookup_by_node("rev-2", &scene, &bounds, Some(2), None);
        assert_eq!(stale["status"], "stale");
        assert_eq!(stale["stale"], true);
        reg.sync_ownership("old", vec![component("stale", None, &[2], 1)]);
        let retained = reg.lookup_by_node("rev-1", &scene, &bounds, Some(2), None);
        assert_eq!(
            retained["matches"][0]["components"][0]["component_name"],
            "SettingsButton"
        );
    }
}
