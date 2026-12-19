//! DT4.1–DT4.3: SourceMap v3 VLQ Decoder & Solid 2.0 Component / Source <-> Scene Lookup.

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
    ownership_revision: Option<String>,
}

pub struct SourceLookupRegistry {
    inner: Mutex<RegistryInner>,
}

impl Default for SourceLookupRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SourceLookupRegistry {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(RegistryInner {
                sourcemap: None,
                components: Vec::new(),
                ownership_revision: None,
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
        g.ownership_revision = None;
    }

    pub(crate) fn needs_ownership(&self, revision: &str) -> bool {
        let g = self.inner.lock();
        g.sourcemap
            .as_ref()
            .is_some_and(|map| map.code_revision == revision)
            && g.ownership_revision.is_none()
    }

    pub fn sync_ownership(&self, code_revision: &str, entries: Vec<ComponentOwnershipEntry>) {
        let mut g = self.inner.lock();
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
        g.components = resolved_entries;
        g.ownership_revision = Some(code_revision.to_string());
    }

    pub fn lookup_by_node(
        &self,
        active_code_revision: &str,
        scene: &Scene,
        bounds: &BTreeMap<u64, BoundsRect>,
        node_id: Option<u64>,
        public_id: Option<&str>,
    ) -> Value {
        let target_ids: Vec<u64> = if let Some(nid) = node_id {
            if scene.node(nid).is_some() {
                vec![nid]
            } else {
                vec![]
            }
        } else if let Some(pid) = public_id {
            scene
                .nodes()
                .iter()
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
        let stale = g
            .sourcemap
            .as_ref()
            .map(|sm| sm.code_revision != active_code_revision)
            .unwrap_or(false)
            || g.ownership_revision
                .as_deref()
                .map(|r| r != active_code_revision)
                .unwrap_or(false);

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
            let comps: Vec<&ComponentOwnershipEntry> = g
                .components
                .iter()
                .filter(|c| c.node_ids.contains(nid))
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
                "components": comps,
            }));
        }

        json!({
            "status": if stale { "stale" } else { "resolved" },
            "stale": stale,
            "activeCodeRevision": active_code_revision,
            "sourcemapRevision": g.sourcemap.as_ref().map(|s| s.code_revision.clone()),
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
        let g = self.inner.lock();
        let stale = g
            .sourcemap
            .as_ref()
            .map(|sm| sm.code_revision != active_code_revision)
            .unwrap_or(false)
            || g.ownership_revision
                .as_deref()
                .map(|r| r != active_code_revision)
                .unwrap_or(false);

        let matching: Vec<&ComponentOwnershipEntry> = g
            .components
            .iter()
            .filter(|c| {
                let file_ok = c
                    .source_file
                    .as_deref()
                    .map(|f| f == source_file_query || f.ends_with(source_file_query))
                    .unwrap_or(false);
                let line_ok = line_filter
                    .map(|lf| c.source_line == Some(lf))
                    .unwrap_or(true);
                file_ok && line_ok
            })
            .collect();

        let mut produced_nodes = Vec::new();
        let mut seen = BTreeSet::new();
        for comp in &matching {
            for &nid in &comp.node_ids {
                if seen.insert(nid) {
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
            "instances": matching,
            "sceneNodes": produced_nodes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
