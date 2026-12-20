#!/usr/bin/env node
// Generate A01/A02 Node API reference inventory and module ledger.
// Run with Node.js v24.24.0 (the pinned reference version). Export names/types are
// inventory shape only and never imply behavior compatibility.
'use strict';
const fs = require('node:fs');
const path = require('node:path');
const Module = require('node:module');
const root = path.resolve(__dirname, '..', '..');
const policyPath = path.join(__dirname, 'api-ledger-policy.json');
const registryPath = path.join(__dirname, 'builtin-registry.json');
const referencePath = path.join(root, 'docs/evidence/node-api-reference-v24.24.0.json');
const ledgerPath = path.join(root, 'docs/evidence/node-api-ledger.json');
const markdownPath = path.join(root, 'docs/specs/node-api-ledger.md');
const validStatuses = new Set(['tested', 'partial', 'unimplemented', 'unsupported', 'unverified']);
const checkMode = process.argv.includes('--check');
const fromReferenceMode = process.argv.includes('--from-reference');

function fail(message) {
  console.error(`api-ledger: ${message}`);
  process.exit(1);
}

function readJson(file) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
  catch (error) { fail(`cannot read ${path.relative(root, file)}: ${error.message}`); }
}

const policy = readJson(policyPath);
const registry = readJson(registryPath);
const expectedNode = String(policy.reference_node_version || registry.reference_node_version || '');
if (!expectedNode) fail('missing reference_node_version');
if (!fromReferenceMode && process.versions.node !== expectedNode && process.env.CAVETTO_NODE_LEDGER_ALLOW_OTHER !== '1') {
  fail(`expected Node v${expectedNode}, got v${process.versions.node}; pass --from-reference or set CAVETTO_NODE_LEDGER_ALLOW_OTHER=1`);
}
if (policy.schema !== 'cavetto-node-api-ledger-policy/v1') fail('unexpected policy schema');
if (registry.schema !== 'cavetto-node-builtin-registry/v1') fail('unexpected registry schema');

function validateRegistry() {
  if (!registry.pure || typeof registry.pure !== 'object') fail('registry.pure must be an object');
  if (!Array.isArray(registry.native) || !Array.isArray(registry.registered)) fail('registry native/registered must be arrays');
  const derived = new Set(Object.keys(registry.pure).filter(name => name !== 'abort-controller'));
  for (const name of registry.native) derived.add(name);
  const registered = new Set(registry.registered);
  if (derived.size !== registered.size) fail('registry.registered does not match pure+native set');
  for (const name of derived) if (!registered.has(name)) fail(`registry.registered missing ${name}`);
  for (const name of registered) if (!derived.has(name)) fail(`registry.registered has unknown ${name}`);
  if (registered.size !== new Set(registry.registered).size) fail('registry.registered has duplicates');
  return registered;
}

function kindOf(value) {
  if (value === null) return 'null';
  const type = typeof value;
  if (type === 'function') {
    try {
      if (/^class\s/.test(Function.prototype.toString.call(value))) return 'class';
    } catch {}
    return 'function';
  }
  return type;
}

function prototypeMembers(value) {
  if (typeof value !== 'function' || !value.prototype) return [];
  try {
    return Object.getOwnPropertyNames(value.prototype)
      .filter(key => key !== 'constructor' && !key.startsWith('_'))
      .sort();
  } catch { return []; }
}

const FUNCTION_METADATA = new Set(['length', 'name', 'prototype', 'arguments', 'caller']);

function exportSurface(api) {
  const out = {};
  for (const key of Object.getOwnPropertyNames(api).sort()) {
    if (key.startsWith('_') || FUNCTION_METADATA.has(key)) continue;
    let value;
    try { value = api[key]; }
    catch { out[key] = { kind: 'accessor' }; continue; }
    const entry = { kind: kindOf(value) };
    const members = prototypeMembers(value);
    if (members.length) entry.prototype_members = members;
    out[key] = entry;
  }
  return out;
}

function buildReference() {
  const originalEmitWarning = process.emitWarning;
  process.emitWarning = () => {};
  const modules = {};
  const names = [...Module.builtinModules].sort();
  let totalExports = 0;
  try {
    // Loading _tls_common before the public module exposes half-initialized
    // circular exports on Node 24. Resolve the public entry point first.
    require('node:tls');
    for (const name of names) {
      const record = { canonical: name.replace(/^node:/, ''), load_status: 'ok', exports: {} };
      try {
        const api = require(name);
        record.exports = exportSurface(api);
        record.export_count = Object.keys(record.exports).length;
        totalExports += record.export_count;
      } catch (error) {
        record.load_status = 'error';
        record.load_error = `${error && error.code ? error.code + ': ' : ''}${error && error.message ? error.message : String(error)}`;
        record.export_count = 0;
      }
      modules[name] = record;
    }
  } finally {
    process.emitWarning = originalEmitWarning;
  }
  return {
    schema: 'cavetto-node-api-reference/v1',
    reference_node_version: expectedNode,
    builtin_module_count: names.length,
    export_count: totalExports,
    export_rule: 'own non-underscore properties excluding Function length/name/prototype; class prototype members listed separately; names/types only, not behavior',
    modules,
  };
}

function validatePolicy(reference) {
  if (!policy.modules || typeof policy.modules !== 'object') fail('policy.modules must be an object');
  const refNames = new Set(Object.keys(reference.modules));
  const policyNames = new Set(Object.keys(policy.modules));
  for (const name of refNames) if (!policyNames.has(name)) fail(`policy missing builtin module ${name}`);
  for (const name of policyNames) if (!refNames.has(name)) fail(`policy has unknown module ${name}`);
  if (!policy.statuses || typeof policy.statuses !== 'object') fail('policy.statuses missing');
  for (const status of validStatuses) {
    if (typeof policy.statuses[status] !== 'string' || !policy.statuses[status]) fail(`policy missing status legend ${status}`);
  }
  for (const [name, entry] of Object.entries(policy.modules)) {
    if (!validStatuses.has(entry.status)) fail(`${name}: invalid status ${entry.status}`);
    if (typeof entry.target_phase !== 'string' || !entry.target_phase) fail(`${name}: missing target_phase`);
    if (entry.alias_of !== null && entry.alias_of !== undefined && !refNames.has(entry.alias_of)) {
      fail(`${name}: alias_of ${entry.alias_of} is not a builtin module`);
    }
    for (const field of ['platform_limits', 'restrictions', 'source_refs', 'evidence', 'tested_surfaces']) {
      if (!Array.isArray(entry[field]) || entry[field].some(value => typeof value !== 'string' || !value.trim())) {
        fail(`${name}: ${field} must be an array of non-empty strings`);
      }
    }
    for (const ref of [...entry.source_refs, ...entry.evidence]) {
      if (!fs.existsSync(path.join(root, ref))) fail(`${name}: referenced path does not exist: ${ref}`);
    }
    if (entry.status === 'tested' && entry.tested_surfaces.length === 0) fail(`${name}: tested status requires tested_surfaces`);
  }
}

function buildLedger(reference, registeredSet) {
  validatePolicy(reference);
  const modules = {};
  const byStatus = Object.fromEntries([...validStatuses].map(status => [status, 0]));
  const byPhase = {};
  let registeredModules = 0;
  let registeredReferenceExports = 0;
  for (const name of Object.keys(reference.modules).sort()) {
    const ref = reference.modules[name];
    const entry = policy.modules[name];
    const canonical = name.replace(/^node:/, '');
    const registered = registeredSet.has(name);
    if (registered) {
      registeredModules += 1;
      registeredReferenceExports += ref.export_count;
    }
    byStatus[entry.status] += 1;
    byPhase[entry.target_phase] = (byPhase[entry.target_phase] || 0) + 1;
    modules[name] = {
      canonical,
      alias_of: entry.alias_of || null,
      registered_in_runtime: registered,
      status: entry.status,
      target_phase: entry.target_phase,
      reference_export_count: ref.export_count,
      platform_limits: entry.platform_limits,
      restrictions: entry.restrictions,
      source_refs: entry.source_refs,
      evidence: entry.evidence,
      tested_surfaces: entry.tested_surfaces,
      note: entry.note || '',
    };
  }
  return {
    schema: 'cavetto-node-api-ledger/v1',
    reference_node_version: expectedNode,
    source_plan: 'docs/specs/node-compat.md',
    reference_inventory: path.relative(root, referencePath).split(path.sep).join('/'),
    methodology: 'Exports are inventoried from the pinned Node reference; status records Cavetto implementation/verification scope and never derives compatibility from export-name presence. Registered export counts are surface inventory only, not a compatibility percentage.',
    summary: {
      reference_builtin_modules: reference.builtin_module_count,
      reference_public_exports: reference.export_count,
      runtime_registered_modules: registeredModules,
      runtime_registered_reference_export_names: registeredReferenceExports,
      by_status: byStatus,
      by_target_phase: byPhase,
    },
    modules,
  };
}

const statusLabels = {
  tested: '已实测',
  partial: '部分实现',
  unimplemented: '未实现',
  unsupported: '明确不支持',
  unverified: '未验证',
};

function code(value) {
  return '`' + String(value).replace(/`/g, '\\`').replace(/\|/g, '\\|') + '`';
}

function buildMarkdown(ledger) {
  const lines = [];
  lines.push('# Node.js API 兼容台账（Linux 优先 / 六端对齐）');
  lines.push('');
  lines.push('- **Status:** A01/A02 生成台账；参考 Node.js `v' + ledger.reference_node_version + '` 的 `node:module` 内置模块与公开导出。');
  lines.push('- **Owning plan:** [node-compat.md](node-compat.md)');
  lines.push('- **Reference inventory:** [../evidence/node-api-reference-v24.24.0.json](../evidence/node-api-reference-v24.24.0.json)');
  lines.push('- **Machine ledger:** [../evidence/node-api-ledger.json](../evidence/node-api-ledger.json)');
  lines.push('- **Generator:** `tools/node-compat/generate-api-ledger.cjs`（由 Node v' + ledger.reference_node_version + ' 运行；`--check` 可离线比对生成结果）');
  lines.push('');
  lines.push('> 公开导出名称/类型与运行时注册只表示表面清单，不表示行为兼容。实现/验证状态来自 `tools/node-compat/api-ledger-policy.json` 与既有运行证据；未列出的 Node API 不因同名导出而算作已支持。');
  lines.push('');
  lines.push('## 摘要');
  lines.push('');
  const s = ledger.summary;
  lines.push(`- 参考内置模块：${s.reference_builtin_modules} 个；参考公开顶层导出：${s.reference_public_exports} 个。`);
  lines.push(`- Cavetto 当前运行时 registry 声明：${s.runtime_registered_modules} / ${s.reference_builtin_modules} 个模块（对应参考导出名称 ${s.runtime_registered_reference_export_names} / ${s.reference_public_exports}；不是兼容率）。`);
  lines.push('- 模块状态分布：' + Object.entries(statusLabels).map(([key, label]) => `${label} ${s.by_status[key]}`).join('，') + '。');
  lines.push('- 目标阶段分布：' + Object.entries(s.by_target_phase).sort(([a], [b]) => a.localeCompare(b)).map(([phase, count]) => `${code(phase)} ${count}`).join('，') + '。');
  lines.push('- 台账原则：每个模块必须盘点；显式 `unsupported`/未实现/未验证不计入兼容；行为证据记录在模块行和机器台账中，不通过伪造成功或跳过测试提高通过率。');
  lines.push('');
  lines.push('## 状态定义');
  lines.push('');
  lines.push('| 状态 | 含义 |');
  lines.push('|---|---|');
  for (const [key, label] of Object.entries(statusLabels)) {
    lines.push(`| ${label} (${code(key)}) | ${policy.statuses[key]} |`);
  }
  lines.push('');
  lines.push('## 全量模块台账');
  lines.push('');
  lines.push('| 模块 | 别名 | 运行时注册 | 状态 | 目标阶段 | 参考导出数 | 已测范围 / 限制 | 源码与证据 |');
  lines.push('|---|---|---|---|---|---:|---|---|');
  for (const name of Object.keys(ledger.modules).sort()) {
    const m = ledger.modules[name];
    const alias = m.alias_of ? `→ ${code(m.alias_of)}` : '—';
    const registered = m.registered_in_runtime ? '是' : '否';
    const notes = [];
    if (m.tested_surfaces.length) notes.push('已测：' + m.tested_surfaces.join('；'));
    if (m.restrictions.length) notes.push(m.restrictions.join('；'));
    if (m.platform_limits.length) notes.push('平台限制：' + m.platform_limits.join('；'));
    if (m.note) notes.push(m.note);
    const refs = [...new Set([...m.source_refs, ...m.evidence])].map(code).join('<br>') || '—';
    lines.push(`| ${code(name)} | ${alias} | ${registered} | ${statusLabels[m.status]} (${code(m.status)}) | ${code(m.target_phase)} | ${m.reference_export_count} | ${notes.join('<br>') || '—'} | ${refs} |`);
  }
  lines.push('');
  lines.push('## 维护方式');
  lines.push('');
  lines.push('```sh');
  lines.push('# 需要 Node v' + ledger.reference_node_version + '；参考端与 Cavetto registry 同步更新后重新生成');
  lines.push('/path/to/node-v' + ledger.reference_node_version + '/bin/node tools/node-compat/generate-api-ledger.cjs');
  lines.push('/path/to/node-v' + ledger.reference_node_version + '/bin/node tools/node-compat/generate-api-ledger.cjs --check');
  lines.push('```');
  lines.push('');
  lines.push('后续每个 R8.2–R13 功能 PR 更新对应模块的 `status`、`tested_surfaces`、`restrictions`、`evidence` 与 `source_refs`，并在存在真实运行证据后提升状态；六端对齐阶段把平台限制与裁决写入 `platform_limits`。');
  lines.push('');
  return lines.join('\n');
}

const registeredSet = validateRegistry();
const reference = fromReferenceMode ? readJson(referencePath) : buildReference();
if (reference.reference_node_version !== expectedNode) {
  fail(`reference inventory version ${reference.reference_node_version} does not match expected ${expectedNode}`);
}
const ledger = buildLedger(reference, registeredSet);
const files = new Map([
  ...(fromReferenceMode ? [] : [[referencePath, JSON.stringify(reference, null, 2) + '\n']]),
  [ledgerPath, JSON.stringify(ledger, null, 2) + '\n'],
  [markdownPath, buildMarkdown(ledger)],
]);

if (checkMode) {
  let stale = false;
  for (const [file, content] of files) {
    if (!fs.existsSync(file)) { console.error(`missing generated file: ${path.relative(root, file)}`); stale = true; continue; }
    if (fs.readFileSync(file, 'utf8') !== content) { console.error(`stale generated file: ${path.relative(root, file)}`); stale = true; }
  }
  if (stale) process.exit(1);
  console.log(`OK: ${ledger.summary.reference_builtin_modules} builtin modules, ${ledger.summary.reference_public_exports} exports; ledger and reference inventory are fresh`);
} else {
  for (const [file, content] of files) fs.writeFileSync(file, content);
  console.log(`Generated ${[...files.keys()].map(f => path.relative(root, f).split(path.sep).join('/')).join(', ')}`);
  console.log(JSON.stringify(ledger.summary, null, 2));
}