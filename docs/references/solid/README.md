# Solid 上游工程参考

> 归档中的缺失资源和网站专用链接采用[上游引用方式](../README.md)，因此链接规范化后的文件不保证与上游逐字节一致；正文不作为 Cavetto 新增规范。

16 项资料按原优先级收录为 7 个文档目录。原文保留原文，目录内有固定提交和原始许可证。资料用于对照，不自动成为 Cavetto 规则。

- **Solid 2.0**：文档取自官方站点所链接的 `v2-rebuild`，基于站点页脚所指向的 MIT 许可证。运行时资料取自固定的 `solidjs/solid` 提交，不能替代对 Cavetto 当前依赖版本的核对。
- **Solid 1.x**：迁移指南的方向是从 1.x 到 2.0；历史运行行为与新 API 分开解读。
- **社区项目**：Solid Primitives 和 Kobalte 提供工程设计参考，不代表 Cavetto 的依赖或后端承诺。

## P0

| 资料与原文版本 | ZIP | 范围 |
| --- | --- | --- |
| [Avoid Unnecessary Effects](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%285%29guides/%281%29avoid-unnecessary-effects.mdx) | [solid-2-guides](solid-2-guides/) | 副作用与派生值；2.0。 |
| [State Management](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%285%29guides/%283%29state-management.mdx) | [solid-2-guides](solid-2-guides/) | 状态归属；2.0。 |
| [App Structure](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%283%29building-apps/%280%29app-structure.mdx) | [solid-2-guides](solid-2-guides/) | 应用组织；区分其中的 Web/应用框架示例与自定义宿主契约。 |
| [Components and JSX](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%282%29concepts/%281%29components-and-jsx.mdx) | [solid-2-guides](solid-2-guides/) | 组件与 JSX；2.0。 |
| [Stores](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%282%29concepts/%282%29stores.mdx) | [solid-2-guides](solid-2-guides/) | 结构化状态；2.0。 |
| [Async Reactivity](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%282%29concepts/%283%29async-reactivity.mdx) | [solid-2-guides](solid-2-guides/) | 异步响应性；2.0。 |
| [Boundaries](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%282%29concepts/%284%29boundaries.mdx) | [solid-2-guides](solid-2-guides/) | 异步和错误边界；2.0。 |
| [Mutations](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%282%29concepts/%285%29mutations.mdx) | [solid-2-guides](solid-2-guides/) | 修改、乐观状态与一致性；2.0。 |
| [Solid for AI Tools](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%285%29guides/%2817%29ai-tools.mdx) | [solid-2-guides](solid-2-guides/) | 官方 AI 指南；core 压缩包另含同版本来源的 Agent skills，不自动启用。 |
| [Solid 2.0 RFCs](https://github.com/solidjs/solid/blob/59c0ad9c1aba1710dd5a9c5b652a743c94b4cc10/documentation/solid-2.0/README.md) | [solid-2-core](solid-2-core/) | 收录官方仓库里的设计规范和提案文件；GitHub 讨论仅链接，不视为已实现契约。 |
| [Solid Universal](https://github.com/solidjs/solid/blob/59c0ad9c1aba1710dd5a9c5b652a743c94b4cc10/packages/universal/README.md) | [solid-2-core](solid-2-core/) | 2.0 为 @solidjs/universal，1.x 为 solid-js/universal；仅参考，不证明 Cavetto 当前兼容。 |
| [Solid Diagnostics](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/reference/%281%29solid-js/%288%29diagnostics/%280%29index.mdx) | [solid-2-diagnostics](solid-2-diagnostics/) | 归档诊断目录、Dev Hooks、核心诊断 JSON 与官方 README。 |
| [Solid Releases](https://github.com/solidjs/solid/blob/59c0ad9c1aba1710dd5a9c5b652a743c94b4cc10/packages/solid/CHANGELOG.md) | [solid-release-notes](solid-release-notes/) | 上游仓库 1.x 历史和 2.x 变更日志，另链接 GitHub Releases。 |

## P1

| 资料与原文版本 | ZIP | 范围 |
| --- | --- | --- |
| [Solid 1.x Migration Guide](https://github.com/solidjs/solid-docs/blob/c32486fb8e61a75d698648064822d54777d77138/src/routes/%286%29migration/%280%29from-solid-1.mdx) | [solid-migrate-from-1](solid-migrate-from-1/) | 迁移方向是 1.x → 2.0，不是 1.x 现行规范。 |
| [Solid Primitives](https://github.com/solidjs-community/solid-primitives/blob/b48f16a8ec1d824c8c8ccd7c98a88a6832100aea/README.md) | [solid-primitives](solid-primitives/) | 社区项目：贡献指南、设计理念、迁移、安全政策和包文档。 |
| [Kobalte](https://github.com/kobaltedev/kobalte/blob/21fec2ebc40caecc25332797afa0017203f4b7cd/apps/docs/src/routes/docs/core/%280%29overview/%280%29introduction.mdx) | [kobalte](kobalte/) | 社区项目：无头、可访问组件文档源码；DOM 模式不等于 Cavetto API。 |

## 讨论与发布入口

- [The Road to 2.0](https://github.com/solidjs/solid/discussions/2425) 与 [Solid 2.0 async 设计讨论](https://github.com/solidjs/solid/discussions/2791)：讨论只链接；目录收录仓库中的规范和提案原文，不把提案判作现行行为。
- [Solid Releases](https://github.com/solidjs/solid/releases)：在线发布列表；离线文档 为仓库中版本化的变更日志。
