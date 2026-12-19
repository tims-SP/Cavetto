# TypeScript / JavaScript 上游工程参考

> 归档中的缺失资源和网站专用链接采用[上游引用方式](../README.md)，因此链接规范化后的文件不保证与上游逐字节一致；正文不作为 Cavetto 新增规范。

按 PR #63 的优先级收录。文档目录内保留上游英文源码、许可证和来源信息；转载许可未明确的 Wiki 正文只链接。引用不等于采纳为 Cavetto 的规范。

每份归档的覆盖范围见下表。文本部分保留原文，不重写正文，部分依赖网站构建或未随附的图片需查看官方页面。

## P0

| 资料 | 固定上游版本 | 许可证 | 归档范围 |
| --- | --- | --- | --- |
| [VS Code Coding Guidelines](vscode-coding-guidelines/) | [`5c6958af0a7f`](https://github.com/microsoft/vscode/blob/5c6958af0a7f476e35087488e2eb2f1e61f4c89f/.github/instructions/coding-guidelines.instructions.md) | MIT | 归档 VS Code 主仓库的同主题官方工程指南；Wiki 原页只链接，未见明确转载许可证。 |
| [VS Code Source Code Organization](https://github.com/microsoft/vscode/wiki/Source-Code-Organization) | [`316021d4f51f`](https://github.com/microsoft/vscode-wiki/blob/316021d4f51f7cb08cd9bfb8fb63dd2fd65365df/Source-Code-Organization.md) | 未核实 | 只列固定版本与官方 Wiki 链接，不镜像全文。 |
| [Redux Style Guide](redux-style-guide/) | [`82edd722b273`](https://github.com/reduxjs/redux/blob/82edd722b27385c2a42713d4ce4b30c8cf512b5b/docs/style-guide/style-guide.md) | MIT | 完整风格指南。 |
| [typescript-eslint Rules](typescript-eslint-rules/) | [`0ae54607866d`](https://github.com/typescript-eslint/typescript-eslint/tree/0ae54607866d6dce5a491a9b5ece09b2a90af3d1/packages/eslint-plugin/docs/rules) | MIT | 全部规则文档源码；含 mdx，但不运行网站生成器。 |

## P1

| 资料 | 固定上游版本 | 许可证 | 归档范围 |
| --- | --- | --- | --- |
| [Microsoft Engineering Playbook](microsoft-engineering-playbook/) | [`0bf3f2ca72e4`](https://github.com/microsoft/code-with-engineering-playbook/blob/0bf3f2ca72e4524238958a0c325bb4170642acad/README.md) | CC BY 4.0（文档）；MIT（代码） | 英文手册的文本章节；不含图片、幻灯片等二进制素材。 |
| [Microsoft TypeScript Coding Guidelines](microsoft-typescript-coding-guidelines/) | [`42f7efcd4a74`](https://github.com/microsoft/TypeScript-wiki/blob/42f7efcd4a74e6bbaecc718adbd9ba88ba48f52d/Coding-guidelines.md) | CC BY 4.0 | 完整编译器项目编码指南。 |
| [Node.js Best Practices](nodejs-best-practices/) | [`dc3d60c29d54`](https://github.com/goldbergyoni/nodebestpractices/blob/dc3d60c29d5483d9ea99cf261bbd6203516a2ba7/README.md) | CC BY-SA 4.0 | 英文正文及 sections 文本章节；不含翻译及二进制素材。 |
| [OWASP Node.js Security](owasp-nodejs-security/) | [`b21ad045cb12`](https://github.com/OWASP/CheatSheetSeries/blob/b21ad045cb12db58263b577b65c0ea9beb7d6527/cheatsheets/Nodejs_Security_Cheat_Sheet.md) | CC BY-SA 4.0 | 完整 Node.js 安全速查文档。 |
| [TSConfig Reference](tsconfig-reference/) | [`901a3821bed4`](https://github.com/microsoft/TypeScript-Website/tree/901a3821bed47ea8f2e5eaa749f3f4f381a05f42/packages/tsconfig-reference/copy/en) | CC BY 4.0（文档）；MIT（代码） | 全部英文选项、分类、章节和 CLI 参考文本。 |
| [API Extractor](api-extractor/) | [`31a9e7c1c9fa`](https://github.com/microsoft/rushstack-websites/tree/31a9e7c1c9fa32f660e1b51b8aac012a6b76d149/websites/api-extractor.com/docs) | CC BY 4.0（文档）；MIT（代码） | 官方站点 docs 文本；不含网站生成器和图片。 |
| [TSDoc](tsdoc/) | [`31a9e7c1c9fa`](https://github.com/microsoft/rushstack-websites/tree/31a9e7c1c9fa32f660e1b51b8aac012a6b76d149/websites/tsdoc.org/docs) | CC BY 4.0（文档）；MIT（代码） | 官方站点 docs 文本，含 TSDoc 规范和标签参考。 |

## P2

| 资料 | 固定上游版本 | 许可证 | 归档范围 |
| --- | --- | --- | --- |
| [TS Style Guide](ts-style-guide/) | [`9a5127bac35d`](https://github.com/ts-dev-inc/ts.dev/blob/9a5127bac35da997cfe9a6cbd49571dab18b5a5f/style.md) | 衍生站点声明 Apache-2.0；Google 原作 CC BY 3.0 | 保留衍生项目的原始声明并额外保留 Google 的上游许可证；不将原作标注为 Apache。 |
| [Airbnb JavaScript Style Guide](airbnb-javascript-style-guide/) | [`8ed19247bef1`](https://github.com/airbnb/javascript/blob/8ed19247bef145e3cc41b24a02dd1fe6d9b5e681/README.md) | MIT | 完整 JavaScript 指南，不包含另行维护的 React 或 CSS 指南。 |

## 补充（原清单未标级）

| 资料 | 固定上游版本 | 许可证 | 归档范围 |
| --- | --- | --- | --- |
| [Clean Code TypeScript](clean-code-typescript/) | [`05a25e8fb8f4`](https://github.com/labs42io/clean-code-typescript/blob/05a25e8fb8f4cdca4e6cfbddd60323c6ddc5aa54/README.md) | MIT | 完整原文，作为设计参考。 |

两份 VS Code Wiki 原页均未镜像：[Coding Guidelines 固定版本](https://github.com/microsoft/vscode-wiki/blob/316021d4f51f7cb08cd9bfb8fb63dd2fd65365df/Coding-Guidelines.md)；[Source Code Organization 固定版本](https://github.com/microsoft/vscode-wiki/blob/316021d4f51f7cb08cd9bfb8fb63dd2fd65365df/Source-Code-Organization.md)。Coding Guidelines 的文档目录是 VS Code 主仓库中另有 MIT 许可的同主题原文。
