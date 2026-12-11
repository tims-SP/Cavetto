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
    source_idx: usize,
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
        let v: Value =
            serde_json::from_str(raw_json).map_err(|e| format!("parse sourcemap json: {e}"))?;
        let version = v.get("version").and_then(Value::as_u64).unwrap_or(0);
        if version != 3 {
            return Err(format!("unsupported sourcemap version {version} (expected 3)"));
        }
        let source_root = v.get("sourceRoot").and_then(Value::as_str).unwrap_or("");
        let sources: Vec<String> = v
            .get("sources")
            .and_then(Value::as_array)
            .ok_or_else(|| "sourcemap missing 'sources'".to_string())?
            .iter()
            .map(|s| {
                let raw = s.as_str().unwrap_or("");
                if source_root.is_empty() {
                    raw.to_string()
                } else {
                    format!("{source_root}{raw}")
                }
            })
            .collect();
        let names: Vec<String> = v
            .get("names")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .map(|n| n.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        let mappings = v
            .get("mappings")
            .and_then(Value::as_str)
            .ok_or_else(|| "sourcemap missing 'mappings'".to_string())?;

        let mut prev_src: i64 = 0;
        let mut prev_orig_line: i64 = 0;
        let mut prev_orig_col: i64 = 0;
        let mut prev_name: i64 = 0;
        let mut lines = Vec::new();

        for line_str in mappings.split(';') {
            let mut gen_col: i64 = 0;
            let mut segs = Vec::new();
            if !line_str.is_empty() {
                for seg_str in line_str.split(',') {
                    if seg_str.is_empty() {
                        continue;
                    }
                    let bytes = seg_str.as_bytes();
                    let mut pos = 0;
                    let dc = decode_vlq(bytes, &mut pos)
                        .ok_or_else(|| "invalid VLQ gen_col in sourcemap".to_string())?;
                    gen_col += dc;
                    if pos >= bytes.len() {
                        continue; // 1-field unmapped segment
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
                        usize::try_from(prev_name).ok()
                    } else {
                        None
                    };
                    if let (Ok(s_idx), Ok(ol), Ok(oc), Ok(gc)) = (
                        usize::try_from(prev_src),
                        u32::try_from(prev_orig_line),
                        u32::try_from(prev_orig_col),
                        u32::try_from(gen_col),
                    ) {
                        segs.push(MappingSegment {
                            gen_col: gc,
                            source_idx: s_idx,
                            orig_line: ol,
                            orig_col: oc,
                            name_idx,
                        });
                    }
                }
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
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("decode inline sourcemap base64: {e}"))?;
        let raw_json = String::from_utf8(decoded)
            .map_err(|e| format!("inline sourcemap utf8: {e}"))?;
        Ok(Some(Self::parse_json(&raw_json, code_revision, artifact_digest)?))
    }

    /// Resolve 1-based generated line & 0-based generated column to original source coordinates.
    pub fn resolve(&self, gen_line_1based: u32, gen_col_0based: u32) -> Option<OriginalLocation> {
        let line_idx = gen_line_1based.checked_sub(1)? as usize;
        let segs = self.lines.get(line_idx)?;
        if segs.is_empty() {
            return None;
        }
        let chosen = match segs.binary_search_by_key(&gen_col_0based, |s| s.gen_col) {
            Ok(i) => &segs[i],
            Err(0) => &segs[0],
            Err(i) => &segs[i - 1],
        };
        let src = self.sources.get(chosen.source_idx)?.clone();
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
        self.inner.lock().sourcemap = Some(parsed);
        Ok(summary)
    }

    pub fn clear_sourcemap(&self) {
        let mut g = self.inner.lock();
        g.sourcemap = None;
        g.components.clear();
        g.ownership_revision = None;
    }

    pub fn sync_ownership(
        &self,
        code_revision: &str,
        entries: Vec<ComponentOwnershipEntry>,
    ) {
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
                    if cavetto_scene_mutation::contract::extract_public_id(&n.attrs).as_deref() == Some(pid) {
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
            let node_pub = node.and_then(|n| cavetto_scene_mutation::contract::extract_public_id(&n.attrs));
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
        let parsed = ParsedSourceMap::parse_json(&sm_json, "rev-1", Some("sha256:abc".into())).unwrap();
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
        assert_eq!(by_node["matches"][0]["components"][0]["source_file"], "apps/solid/App.jsx");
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
