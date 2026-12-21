# 上游参考资料

本目录是非规范性知识库。规范采纳及冲突裁决见 [Cavetto 规范裁决政策](../standards-policy.md)。

## 归档与引用

- 保留已归档正文、原始出处、已知上游版本与许可证；未归档的图片、视频、代码、翻译或其他页面优先使用上游有效链接，不要求为链接完整性复制资源。
- 对缺失文件，优先链接到可核实的固定版本上游文件；网站专用路径改用官方网站 URL。链接规范化是归档适配，不代表上游正文逐字节未修改或新规则已获采纳。
- Rustdoc 符号引用优先链接已核实的 API 页面或源码；无法精确定位的条目保留明确的 API 检索入口。
- 如果上游原始目标也不存在，不构造虚假资源地址；明确标记并引用原始上下文或已核实的替代入口。
- 内部路径继续由 [文档检查工具](../../tools/docs_catalog.py) 校验；外部站点的可达性不作为每次 CI 的联网门禁。

## 上游 Agent 指令归档

Cavetto 的唯一项目指令入口是根目录 [AGENTS.md](../../AGENTS.md)。上游项目原名为 `AGENTS.md` 或 `CLAUDE.md` 的文档，在本目录分别归档为 `UPSTREAM-AGENTS.md` 与 `UPSTREAM-CLAUDE.md`；仅改文件名，保留原始内容。它们是研究资料，不应作为本仓库 Agent 指令自动加载或执行。归档中的 `@AGENTS.md` 等原始引用仍表示上游项目的原始文件名，对应同目录的 `UPSTREAM-AGENTS.md`，不指向 Cavetto 的根指令。

## 来源索引

- [Rust](rust/README.md)、[TypeScript / JavaScript](typescript/README.md)、[Solid](solid/README.md)。
- [Node.js v24.24.0](node/node-v24.24.0/README.md)。
- [Rune 固定版本](https://github.com/anomalyco/rune/tree/dbc123fea7ed079d32b496bfdcfea5623bf8735a)、[UI 参考](ui/)、[Apple HIG](https://developer.apple.com/design/human-interface-guidelines/)。

对于此前未记录精确归档提交的参考项目，本轮缺失文件的上游链接指向核实目标存在时的固定提交，不能将该提交反推为归档原文的版本。
