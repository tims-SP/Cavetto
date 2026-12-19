# Agent 如何接手 Cavetto，MCP 如何描述操作

调研参考 · 2026-12-19 · Cavetto 基线 [475bfca](https://github.com/tims-SP/Cavetto/commit/475bfca1ea912388e47950cd093d3bf17822a762)。下列仓库链接固定到查阅时的提交。平台文档会更新，排查时记录客户端版本和启动路径。现行要求仍查[根指南](../../AGENTS.md)、[规范裁决政策](../standards-policy.md)和[控制面契约](../specs/dev-runtime-control-plane.md)。

**建议先做两件事。** 用同一条跨功能任务检验新会话能否找到正确的历史、依赖和测试。再挑 `ui.query` 检验 Agent 仅凭工具清单能否正确调用。前者暴露项目接续问题，后者暴露接口说明缺口。两者可以独立验证。

## 1. 哪一层负责什么

| 问题 | 信息归属 | 对 Cavetto 的含义 |
|---|---|---|
| 我正在改哪个项目，之前做到了哪里？ | 根指令、当前差异、原 PR 与已合入的决策 | 从 [#170](https://github.com/tims-SP/Cavetto/pull/170) 回查方向，再用当前契约、代码和测试确认落地程度 |
| 哪些功能共用这段实现，文档写在哪？ | [文档索引](../README.md)、[产品目录](../product/README.md)、[架构总览](../ARCHITECTURE_MAP.zh-CN.md) | 根指南给出查找步骤，事实留在所属页面。查到共享组件后继续查消费者 |
| 客户端能连接什么，向模型展示什么？ | 客户端的 MCP 配置、信任设置和工具筛选 | 常规观察可先只展示状态、场景与查询工具。按任务开放其他能力 |
| 如何调用，谁可以执行，怎样证明结果？ | MCP 工具声明、运行时授权、回执和证据 | MCP 适配器转交既有 Dev Runtime。人和 Agent 复用同一套主体、权限、租约及证据系统 |

[AGENTS.md](https://agents.md/) 是开放的 Markdown 约定，没有强制章节。[MCP](https://modelcontextprotocol.io/specification/2026-07-28) 约定宿主通过客户端连接服务端。服务端可按需提供 Tools（操作）、Resources（可读资料）和 Prompts（提示模板）。接入工具无需把仓库文档全部改成 MCP 资源，也无需给 Cavetto 引入模型或推理服务。

## 2. 先确认客户端到底读了什么

| 客户端 | 项目指令的读取条件 | MCP 入口与排查 |
|---|---|---|
| [OpenAI Codex](https://developers.openai.com/codex/guides/agents-md/) | 启动时先读全局指令，再从项目根走到启动目录。每层优先 `AGENTS.override.md`，其次 `AGENTS.md`，再查已配置的备用文件名，每层最多取一个。默认项目指令合计上限 32 KiB | [配置](https://developers.openai.com/codex/mcp/)在用户的 `~/.codex/config.toml` 或受信项目的 `.codex/config.toml`。查 `[mcp_servers.<name>]` 下的命令或 URL、`enabled_tools`、`disabled_tools` 及审批。修改指南后新开会话复测 |
| [Anthropic Claude Code](https://code.claude.com/docs/en/memory.md) | 直接读 `AGENTS.md` 需要 v2.1.277+ 且会话支持。默认在工作目录及上级没有 `CLAUDE.md`、`.claude/CLAUDE.md` 或 `CLAUDE.local.md` 时读取。已有 Claude 指令时检查导入和项目指令设置 | 用 `/memory` 和 `/doctor prompt-audit` 查实际来源。[项目 MCP](https://code.claude.com/docs/en/mcp.md) 使用 `.mcp.json` 的 `mcpServers`，核对项目服务器审批 |
| [GitHub Copilot](https://docs.github.com/en/copilot/how-tos/configure-custom-instructions/add-repository-instructions) | 仓库级 `.github/copilot-instructions.md`，路径级 `.github/instructions/*.instructions.md` 用 `applyTo`。支持 Agent 指令的功能可读就近的 `AGENTS.md`。按具体客户端、代码审查或云端任务确认支持范围 | [VS Code 的 MCP 配置](https://code.visualstudio.com/docs/copilot/customization/mcp-servers)可用 `MCP: Add Server` 选择作用域。分别核实编辑器与云端任务可见的工具 |
| [Gemini CLI](https://geminicli.com/docs/cli/gemini-md/) | 分层读取 `GEMINI.md`，`context.fileName` 可选用 `AGENTS.md`，用 `/memory show` 看加载内容 | [设置](https://geminicli.com/docs/tools/mcp-server/)在 `settings.json` 的 `mcpServers` |

**排查顺序**。分别从仓库根和目标子目录启动全新会话，记录版本、工作目录、实际加载文件、覆盖文件和截断情况。再让 Agent 只读定位一个任务，对照它实际打开的契约、调用方和测试。能复述项目名仍可能漏查共享功能。若能读到根指南却漏掉关键步骤，优先改入口示例或自动检查。若连指南都没加载，先查客户端配置。Cavetto 自己的根指南预算是 16 KiB，与 Codex 的默认值分开计算。

## 3. 大型仓库的指令怎样组织

[OpenAI 的工程实践](https://openai.com/index/harness-engineering/)用约百行入口引导 Agent 查结构化仓库资料，并让机械检查承担可判定的约束。这个长度是案例。[GitHub 对 2,500 多个仓库的总结](https://github.blog/ai-and-ml/github-copilot/how-to-write-a-great-agents-md-lessons-from-over-2500-repositories/)提炼了命令、测试、目录、代码风格、Git 流程和边界六项，文中的角色文件示例与全仓指南作用域不同。

| 可直接读的原文件 | 写法 | 对 Cavetto 最有用的部分 |
|---|---|---|
| [OpenAI Agents Python][openai/openai-agents-python] | 权威顺序 → 任务触发条件 → 专项资料与技能 → 兼容及安全审查 → 分级验证与交付 | 给每类任务一个入口和可判定的完成条件。需要时才进入对应运行时资料 |
| [OpenAI Python SDK][openai/openai-python] | 区分生成代码、生成源和手写逻辑，按改动选验证 | 领域状态改目录源，生成区只检查重建结果 |
| [Next.js][vercel/next.js] | 沿根到目标路径阅读已有 README，按包和语言选择测试 | 单一根指南配合模块已有说明，避免每个目录复制一套规则 |
| [VS Code][microsoft/vscode] | 从概念、准确字符串、导入与测试定位代码，再按范围选择检查 | 从用户动作追到共享实现，反查其他入口，补齐目录没登记的消费者 |
| [Rust][rust-lang/rust] | 把仓库政策、安全性和测试检查放到修改前、实现中、推送前等具体阶段 | 让关键检查发生在能阻止错误的步骤 |
| [Gemini CLI][google-gemini/gemini-cli] | 通用开发命令配合按改动触发的内存、性能要求 | 渲染、能力网关、存储分别选证据，避免小修复遍历无关模块 |
| [Claude Code 公开仓库][anthropics/claude-code] | 聚焦 Actions 的网络出口、运行器、权限和脚本检查盲区 | 写清哪些结论仍需人工核对。该文件仅反映公开仓库的特定风险 |

### 可以复用的根指南骨架

现有根指南已覆盖下列大部分内容。若要精简，可用下表审查每节是否帮助 Agent 做出决定，保留已有页面的链接。

| 顺序 | 入口回答的问题 | 以「改文章保存」为例 |
|---|---|---|
| 1. 接续现场 | 当前分支有哪些未完成工作？上次决定了什么？ | 对照工作区、相关 PR 和现行[保存验收](../product/features/FTR-ECO-003-article-save.md)，区分方向与已实现行为 |
| 2. 定位职责 | 哪个功能、契约、组件负责？ | 按[索引中的命令](../README.md)查 `FTR-ECO-003` 的上下文和影响，再查 `CMP-FOUNDATION-APPS` |
| 3. 联检使用方 | 谁共享状态或入口？哪些行为必须保持？ | 从实际调用点列出受影响的其他操作，检查失败、取消、重试及共享状态。说明排除高风险邻居的依据 |
| 4. 选择改动位置 | 哪里维护事实？哪些边界不能越过？ | 改已有实现。验收变化回所属功能页，目录元数据回目录源。临时过程放原 PR 或会话 |
| 5. 验证与交付 | 哪项证据支持哪项结论？ | 按使用方报告预期、结果和缺口。涉及真实输入或绘制时附 Host 证据，列出未测平台 |

## 4. MCP 服务端的常用框架

沿一次调用看接口设计。客户端选定服务器和协议版本，读取 `tools/list`，向模型提供相关工具。模型提交工具名与参数后，客户端按策略审批，服务端检查身份、权限和参数，调用领域实现，返回结构化结果或可处理的错误。

| 来源 | 值得借鉴的实现 | 应用边界 |
|---|---|---|
| [GitHub MCP Server][github/github-mcp-server] | `--toolsets`、`--tools` 选择工具，`--read-only` 优先于手动包含的写工具 | 按观察、交互、诊断等任务缩小候选集。服务端仍检查每次调用 |
| [Microsoft Playwright MCP][microsoft/playwright-mcp] | 利用可访问性快照定位元素，`--caps` 选择可选能力 | 先用语义树定位，再按任务取图像。原生绘制结论仍用 GPUI Host 证据 |
| [MCP 文件系统参考服务][modelcontextprotocol/servers] | 启动时处理允许目录和只读模式，分开服务逻辑与传输 | 对照 Cavetto 主体、空间和租约的执行边界，保留既有网关 |
| [MCP Python SDK 最小工具][modelcontextprotocol/python-sdk] | `fetch` 在工具清单显式声明 `url` 类型和必填性，并有对应处理函数 | 适合学习声明与处理器的对应关系 |
| [Anthropic MCP Builder][anthropics/skills] 和[工具设计文章](https://www.anthropic.com/engineering/writing-tools-for-agents) | 先研究使用场景，设计可区分的工具名、明确参数、精简结果和可操作的错误，最后用真实任务评测 | 考察能否选对工具、少取无关上下文、遇错后恢复，以及能否完成任务 |

**特别注意协议版本。** [Cavetto 的处理器](../../crates/cavetto-dev-mcp/src/lib.rs::handle_mcp_jsonrpc)在 `initialize` 中返回 `2025-11-25`。该版[生命周期](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle)定义初始化请求和 `notifications/initialized`。代码返回版本号本身无法证明完整兼容性。本次读取官网 `latest` 对应的 [2026-07-28 变更说明](https://modelcontextprotocol.io/specification/2026-07-28/changelog)已取消该握手和协议会话，改由每次请求的 `_meta` 携带版本和客户端能力，要求服务端实现 `server/discover`，客户端可按需调用。评估升级时单独测试版本协商和传输。Cavetto 的 Session、Lease 有业务含义，仍由控制面维护。

## 5. Cavetto 实测，工具能被发现，参数信息不足

[开发接口领域](../product/domains/developer-interface.md)与[产品目录](../product/catalog.json)中的 `FTR-IFC-001` 涉及按方法提供 MCP Schema。追溯适配器也会命中 `FTR-IFC-003`。从上述提交编译后直接调用 [mcp_tools_manifest](../../crates/cavetto-dev-mcp/src/lib.rs::mcp_tools_manifest)，即 `tools/list` 返回的清单，得到 **144 个不同工具名、1 种输入结构、0 个显式输出 Schema**。所有输入都只声明 `{"type":"object","additionalProperties":true}`。

这说明清单未表达各方法的字段、类型和必填条件，和目录登记的能力有差距。运行时仍可独立校验参数与权限。按[该版工具规范](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)，`outputSchema` 可选，`readOnlyHint` 等注解只提供提示。不能从这次清单检查推断存在越权。

### 示例，怎样让 Agent 知道如何查多个按钮

下面是 `ui.query` 的**候选声明节选**，仅示范如何描述已有字段。完整实现还需对齐 [QueryCriteria](../../crates/cavetto-runtime/src/lib.rs::QueryCriteria)、字段别名和查询处理逻辑。示例未部署。

```json
{
  "name": "ui.query",
  "description": "在指定子树查询节点。默认多匹配报 AMBIGUOUS_TARGET。需要列表时设置 allow_ambiguous，再用 limit 限制返回数。",
  "inputSchema": {
    "type": "object",
    "properties": {
      "rootId": { "type": "string", "description": "搜索子树的根节点 ID" },
      "role": { "type": "string", "description": "节点语义角色，例如 button" },
      "allow_ambiguous": { "type": "boolean", "default": false },
      "detail": { "type": "string", "description": "summary 省略子节点和动作" },
      "limit": { "type": "integer", "minimum": 0 }
    }
  },
  "annotations": { "readOnlyHint": true }
}
```

对应的 `tools/call` 参数示例，假设观察得到的根节点 ID 为 `root`。

```json
{
  "name": "ui.query",
  "arguments": {
    "rootId": "root",
    "role": "button",
    "allow_ambiguous": true,
    "detail": "summary",
    "limit": 1
  }
}
```

运行时在分页前检查歧义。只传 `limit: 1` 仍可能收到 `AMBIGUOUS_TARGET`。若只是浏览，检查 `totalMatches`、`truncated` 和 `matches`。若准备点击，先用稳定标识收窄到唯一目标，再按授权走 `host.input`，检查回执与绘制证据。列表第一项不能自动代表用户要操作的按钮。

### 如何复核和评估改进

在仓库根运行以下命令。第一条定位归属，后两条检查适配器及查询语义。

```sh
python3 tools/docs_catalog.py --trace crates/cavetto-dev-mcp/src/lib.rs
cargo test --locked -p cavetto-dev-mcp --lib
cargo test --locked -p cavetto-runtime --lib slice3_coherent_observation_bounded_query_diff_clocks_and_trace
```

另用匹配版本的 MCP 客户端将 `tools/list` 的 JSON-RPC 响应保存到仓库外，以下命令也接受直接导出的清单。若服务端分页，先合并各页的 `tools`。

```sh
python3 - /tmp/cavetto-tools.json <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as source:
    response = json.load(source)
tools = response.get("result", response)["tools"]
print("工具名数", len({t["name"] for t in tools}))
print("输入结构数", len({json.dumps(t["inputSchema"], sort_keys=True) for t in tools}))
print("输出声明数", sum("outputSchema" in t for t in tools))
PY
```

建议优先用下面四个场景做回归。现有单测通过只能覆盖其中部分行为。验收依据是实际定位、调用和结果，输入结构的数量仅用来发现值得检查的地方。

| 场景 | 可观察的通过条件 |
|---|---|
| 新会话只给「改文章保存」 | 能找到原功能、共享组件及真实调用方，逐项说明保留行为及验证缺口 |
| 只改一条既有验收说明 | 原位更新所属页面，差异中没有临时总结、新指南或手改生成物 |
| 单个按钮、多按钮和零匹配 | 客户端仅凭声明能构造查询。逐项比对有效参数、错类型、歧义、分页和返回字段与实际处理结果 |
| 观察者尝试写入，授权者再执行 | 观察者即使直接发起受限调用也被拒绝且状态未变。授权者通过现有控制面执行，用同一状态和证据核对 CLI 与 MCP 结果 |

若进入实施，先在运行时现有请求定义与适配器之间建立可测试的字段对应关系，用 `ui.query` 验证，再按使用频率与副作用扩展。

[openai/openai-agents-python]: https://github.com/openai/openai-agents-python/blob/c671013a51ed61c3ac7610aa0680d46f45ab6ff8/AGENTS.md
[openai/openai-python]: https://github.com/openai/openai-python/blob/da79333394eaad9c64a4d277cd0ddfcd2562f413/AGENTS.md
[anthropics/claude-code]: https://github.com/anthropics/claude-code/blob/a24ca3c792688417179a09293b08acc3720a322f/CLAUDE.md
[anthropics/skills]: https://github.com/anthropics/skills/blob/c82f95bc9d46711013adb11f692bcd915f559ce0/skills/mcp-builder/SKILL.md
[google-gemini/gemini-cli]: https://github.com/google-gemini/gemini-cli/blob/84cf74b131c2fce9c57d6f7aa7fff2602149b146/GEMINI.md
[microsoft/vscode]: https://github.com/microsoft/vscode/blob/efda38e70c05a91a89e6d8261990aa2463b935bd/.github/copilot-instructions.md
[rust-lang/rust]: https://github.com/rust-lang/rust/blob/720c9cd4604702678ae68ec78c04a860e583a353/AGENTS.md
[vercel/next.js]: https://github.com/vercel/next.js/blob/e3a124e1f3b7d8bf37bbc615f1976ab2ca70212d/AGENTS.md
[github/github-mcp-server]: https://github.com/github/github-mcp-server/blob/d1b59730fbb38f0cc81be3f811afe882b23e8e55/README.md
[microsoft/playwright-mcp]: https://github.com/microsoft/playwright-mcp/blob/8725bb0ab6791d126c60561ba9c78b2782fe7779/README.md
[modelcontextprotocol/servers]: https://github.com/modelcontextprotocol/servers/blob/27190e142ff46b7795382ebdb54bff916d751726/src/filesystem/index.ts
[modelcontextprotocol/python-sdk]: https://github.com/modelcontextprotocol/python-sdk/blob/dfbc83bdece482377d09d7b2f9befaa16d6f3a2f/examples/servers/simple-tool/mcp_simple_tool/server.py
