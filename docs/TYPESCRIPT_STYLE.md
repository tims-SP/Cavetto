# Cavetto TypeScript / JavaScript Style

- **规范采纳与冲突裁决：** [standards-policy.md](standards-policy.md)；具体语言规则及已明确不采用的条款仍以本文件为准。

- **Status:** 现行工程规范；适用于新增和修改的 TypeScript、JavaScript 源码，存量逐步迁移收敛。
- **参考归档（仅作候选规则来源）：** [references/typescript/README.md](references/typescript/README.md) 收录的 13 份 TS/JS 归档，以及 [references/solid/README.md](references/solid/README.md) 收录的 7 份 Solid 归档。
- **与架构规则的关系：** 本文件约束代码风格、类型纪律与 Solid 响应式写法；模块分层、依赖方向和真实 import 检查由 [architecture-policy.json](architecture-policy.json) 与 G03 约束；方向与工程原则以 [AGENTS.md](../AGENTS.md) 为准。

### 明确不采用的条款

以下内容直接从参考材料中剔除，不作为 Cavetto 规则：

- **Google TypeScript Style Guide / ts-style-guide：** 不采用单引号约定——本仓库既有 TS/JS 主要使用双引号；不采用“default export 一刀切禁止”——Solid 应用入口等框架约定允许 default export，共享模块仍优先命名导出；不采用对 `@ts-expect-error` 的绝对禁用——Cavetto 允许局部、带原因、范围最小化的 `@ts-expect-error`，仍禁止 `@ts-ignore`/`@ts-nocheck`。
- **Airbnb JavaScript Style Guide：** 不采用其单引号约定、React/JSX 专属规则，以及把 Airbnb 的 ESLint 配置整体搬入本项目；只把通用的 JS 命名、解构、函数和不可变性规则用于现有 JS/JSX 兼容代码。
- **VS Code Coding Guidelines：** 不采用 tabs、版权头、VS Code/nls/Electron 专属架构约束、强制注释字数上限，以及与 VS Code 产品代码绑定的分层/依赖注入规定；保留 2 空格缩进、简洁注释、async/await 优于 `.then` 等通用部分。
- **Microsoft TypeScript Coding Guidelines：** 不采用 4 空格缩进、面向 TypeScript 编译器贡献者的内部流程与构建约定，也不采用“绝对不用 `null`”——项目内部缺省优先 `undefined`，但外部协议确有 `null` 语义时如实使用；保留命名、显式类型、不可变入参等通用规则。
- **Microsoft Engineering Playbook：** 不把其组织流程、Agile/DevOps、ML、云部署、可访问性/性能全手册搬入代码规范；仅作为 CI、代码评审、安全和依赖治理的流程参考，不据此新增本文件之外的门禁。
- **Redux Style Guide：** 不采用 React-Redux 组件/hooks 专属规则，不要求在 Cavetto 中把所有状态都放进 Redux，也不把 Redux Toolkit 当成唯一状态库；只在其使用处采用状态不可变、reducer 纯函数、可序列化、单一 store 等核心规则。
- **Node.js Best Practices / OWASP Node.js Security：** 不把 Express/Node 服务端目录结构、认证中间件、Cookie/CSRF 模板、云部署与监控方案直接搬入 GPUI 应用和本地工具；只取输入校验、错误处理、不阻塞 event loop、不泄漏敏感信息、避免危险函数/ReDoS 等通用安全规则。
- **TSConfig Reference：** 不强制与现有 esbuild/Node 构建冲突的 `module`/`moduleResolution` 组合；`noUncheckedIndexedAccess`、`exactOptionalPropertyTypes` 当前先做基线审计，不立即作为全仓门禁，但也不永久关闭。
- **TSDoc / API Extractor：** 不引入 API Extractor、Rush 或 API report 工具链作为当前门禁；TSDoc 只采用注释语法和公共契约标签，且 TS 中不使用 JSDoc 类型注释。
- **typescript-eslint：** 当前不新增 ESLint 门禁，也不照搬全部规则；规则归档仅作为后续 lint 配置的候选清单及评审 checklist。
- **Clean Code TypeScript：** 不把“小函数/小文件”机械化成行数阈值，不把其所有经验规则上升为硬性门禁；采用命名、单一职责、不可变、错误处理和注释的通用原则。
- **Solid 2 指南/核心/诊断/Release Notes/迁移：** 不采用 Solid 1 迁移细则、Solid Router/Start 的服务端全栈约定、`@solidjs/web` DOM JSX 类型和 SSR 部署模板；Cavetto 是自定义 renderer，只采用与 Solid 2 响应式、所有权、JSX 类型和诊断相关的规则。
- **solid-primitives / kobalte：** 不作为新增依赖来源；如项目已使用或后续引入，其代码遵循本文件同一套 TS/TSX 与 Solid 2 规则，不因其上游约定获得例外。

除上述剔除项外，本文件只保留 Cavetto 当前需要的规则；参考归档本身不是规范性来源。

## 1. 源码语言选择

- **Cavetto 自有源码以 TS/TSX 为优先。** 新应用逻辑、共享模块、SDK、测试和可复用工具默认使用 `.ts`/`.tsx`；非必要不新增 `.js`/`.jsx`/`.mjs`/`.cjs`。
- 现有 JS/JSX 不要求一次全量改写；按影响范围拆分 PR 迁移到 TS/TSX，未迁移项必须留在清单中，不能标为已完成。
- 确需保留 JavaScript 的情况（平台/工具链限制、历史入口、真实 JS 兼容性样本等）必须说明原因，并提供 JSDoc 或可核查的 `.d.ts` 声明使其接受类型检查；不能提供检查的特殊环境例外要记录原因并做针对性验证。
- 生成 JS、第三方代码和真实 JS 兼容性样本不强制改写；SpiderMonkey 执行的 JS 是运行时输入，不受本文件约束。
- `tools/node-compat` 是独立的 Node 兼容研究与 CJS 兼容层：保留其 `.cjs` 形态，不把 CJS 扩散到应用或其他工具代码；其中的新逻辑优先放到 `.ts`/`.mjs`，原有 `.cjs` 在专项收拢时再评估。

## 2. 命名与模块结构

- 类型、接口、枚举、类、组件使用 `PascalCase`；变量、函数、方法、属性使用 `camelCase`；模块级真正不变的常量可用 `UPPER_SNAKE_CASE`；枚举成员使用 `PascalCase`。
- 使用完整词和一致的缩略词写法（如 `userId`、`httpClient`、`htmlElement`），不用无意义缩写、不用 `I` 前缀表示接口；私有字段/方法用 `private` 修饰，不用下划线前缀作为主要可见性手段。
- 文件名沿用仓库现有约定，组件文件与已有目录风格保持一致；迁移时不为“统一文件名”无故重命名已有文件。
- 模块按职责拆分，避免一个巨型模块混合无关职责；优先函数、纯对象和模块级导出，不用仅装静态方法的容器类，也不用 `namespace` 组织代码。
- 公共入口显式列出导出项；`export *` 只用于纯类型汇总且确认无冲突、无泄漏内部实现的场景。禁止导出可变的 `export let`/可变单例绑定；状态通过函数、store 或显式对象暴露。
- 外部导入、跨包导入和内部相对导入保持清晰边界，不通过深层相对路径绕过公共入口；模块公共入口由所属包/目录明确。

## 3. 类型检查与严格度

- **`strict: true` 是基线**，通过仓库根 [tsconfig.json](../tsconfig.json) 与 `npm run typecheck`（`tsc -p tsconfig.json --noEmit`）检查；复用现有构建和测试链，不引入新的类型检查器。`npm run test:ts` 已串联 `typecheck`。
- 已同时启用 `noImplicitOverride`、`noFallthroughCasesInSwitch`、`noUncheckedIndexedAccess` 与 `exactOptionalPropertyTypes`（2026-12-16 基线审计仅 11 + 4 处错误，已全部修复；`tsc` 0 错误）。
- 当前检查范围：`tsconfig.json` 的 `include` 覆盖 `packages/*/src/**/*.ts`、`packages/*/*.d.ts`、`tests/ts/**/*.ts`、`apps/*/**/*.tsx` 与 `*.d.ts`、`shared/**/*.ts`、`renderers/**/*.ts` 及 `packages/ui-kit/**/*.ts(x)`。必要的 JS 通过相邻 `.d.ts` 接受同一套检查：`apps/settings-redux/store.d.ts`（对应 `store.js`）、`shared/scene.d.ts`（对应 `scene.js`）、`packages/cavetto-devtools-redux/index.d.ts`（对应 `index.js`）、`packages/cavetto-test-sdk/index.d.ts`（对应生成的 `index.mjs`）；不得以“这是 JS”为由逃避检查。
- 禁止通过退回 JS、滥用 `any`、类型断言、`@ts-ignore` 或关闭检查来掩盖类型错误：
  - 不新增显式 `any`；外部输入先用 `unknown`，在边界处校验并立即收窄，不把 `unknown` 直接传播到业务层；
  - 禁止 `@ts-ignore` 和 `@ts-nocheck`；确需压制单行错误时使用 `@ts-expect-error` 并写原因，禁止大范围压制；
  - 禁止 `as any`；`as` 断言只能用于已经过运行时验证或类型系统无法表达但已证明安全的边界；能用 `satisfies` 或类型标注表达的不用断言；
  - 避免非空断言 `!`；确属不变量时用显式运行时检查/抛错证明，或在极小范围内写注释说明为什么一定非空；
  - 存量 `any` 随代码改动逐步清理，新增 API 不得扩大存量。
- 公共 API（`packages/`、`shared/` 及对外导出）必须明确输入、输出和错误契约；实现变化同步更新 `.d.ts`。
- 状态建模优先使用可辨识联合和明确的结构类型，不用多组布尔值和任意字符串堆叠隐式状态机；需要对外表达的联合类型不得退化成 `any`/`string`。
- 项目内部新 API 的“缺省值”优先使用 `undefined`，需要保留 JSON/外部协议 `null` 语义时如实建模并在边界转换；不用多层可空类型别名掩盖缺失含义。
- 数组使用 `for...of`/标准迭代方法遍历，不用 `for...in` 遍历数组；不用 `new Array(n)` 作为普通填充或 `delete` 删除数组元素；数组和对象入参按只读处理（见第 5 节）。

## 4. 语言、异步与取消

- 自有 TS/JS 使用 ES Modules：`import`/`export`，Node 内置模块统一 `node:` 前缀；类型导入优先 `import type`；除维护 CJS 兼容层外不使用 `require`，也不使用 `namespace`。
- 默认使用 `const`，不用 `var`；比较使用 `===`/`!==`；不保留未使用的导入、变量和参数。每个局部变量单独声明；控制流语句使用花括号（单行 `if` 可按需省略）；语句显式写分号，不依赖 ASI。
- 优先使用对象/数组解构、对象简写、模板字符串、默认参数和剩余参数；不重赋值函数参数，不修改共享入参对象；避免用 `arguments`，用 rest 参数或显式参数。
- 禁止使用 `eval`、`Function` 构造器、`with`、`debugger`、原始类型包装对象（`new String`/`new Boolean`/`new Number`），不修改内置对象或直接操作 `prototype`。
- 异常只抛出 `Error` 或子类，使用 `new Error(...)` 创建；需要保留底层错误时使用 `cause`。空 `catch` 只有在注释说明原因时才允许，禁止只打印不处理或把错误伪装成成功。
- **async/await 允许且鼓励用于异步流程。** 不因风格原因禁用 async/Promise，也不把异步强行改写为回调。
- Promise/async 契约要明确：
  - 异步函数返回明确的 `Promise<T>`，错误通过 `reject`/异常传播，不静默吞错；优先 `async`/`await` 而非链式 `.then()`；
  - 不允许未处理的 Promise rejection；不无意中遗留 floating promise，确需后台执行时显式记录处理方式；
  - 网络、I/O 和跨进程调用支持取消（如 `AbortSignal` 或现有协议取消机制）并设置合理超时；
  - 需要清理的资源使用 `finally` 或显式清理路径；
  - 不在 UI 主线程或脚本 event loop 上执行长同步循环或阻塞操作；CPU 密集任务放 worker/子进程或拆分为可让出回合的异步步骤。
- `catch` 中把错误视为 `unknown` 并收窄；跨层传播时保留错误分类，不把结构化错误压平成字符串。
- 遵守严格 CSP 与应用隔离：自有应用源码不使用 `eval`/`new Function` 或依赖内联脚本；宿主能力通过 Host/Scene/Capability 契约访问，不直接绕过边界访问引擎或宿主内部对象。
- 输入与安全边界：
  - 外部输入（JSON、URL、环境变量、IPC/协议消息、宿主返回值）必须在边界校验后再进入业务逻辑；错误信息不透传堆栈、密钥、令牌或内部路径；
  - 拼接外部输入到字符串/脚本/查询时使用明确的编码或转义 API；禁止构造并执行不可信字符串；
  - 不可信输入不要交给高风险正则（避免 catastrophic backtracking/ReDoS），必要时限制长度或改写为线性匹配；
  - 不通过修改第三方库来迎合本规范；需要适配时写在 Cavetto 自己的边界层，并锁定依赖版本，定期审计依赖安全更新。

## 5. 函数、类与不可变性

- 顶层命名函数优先使用 `function` 声明，便于提升/检索和明确返回类型；回调、短内联变换可使用箭头函数；不使用不必要的函数表达式。
- 函数保持单一职责，优先早返回和清晰的控制流；避免布尔参数改变函数行为、过多位置参数和无必要的可选参数堆叠；参数超过 3 个或语义相近时优先用具名 options 对象。
- 公开导出的函数和公共方法写明确返回类型；内部回调在类型明显时可依赖推断，不强制所有局部变量写类型。
- 对象、数组和函数入参默认只读：不修改调用方传入的对象/数组，需要变换时返回新值或使用显式更新 API；`readonly`/`ReadonlyArray`/`Readonly<T>` 用于公共契约和跨模块边界。
- **例外：** Solid store 的 draft 原地修改是框架规定的响应式更新方式（见第 7 节），不属于违反不可变性；除此之外不原地修改共享状态。
- 类只用于确有状态、生命周期或资源封装的对象；纯工具函数不封装成类。类成员显式标注可见性，不可变字段用 `readonly`；实现基类/接口方法时使用 `override` 并保持签名一致；不写无意义的 getter/setter 透传字段。
- 不保留死代码、注释掉的旧实现和无主 TODO；如需保留待办，写清原因、条件或关联 issue。

## 6. Redux 约定（使用 Redux 的 app/包）

- 每个应用一个 store；状态必须可序列化，不放 class 实例、函数、Promise、`Map`/`Set` 或 `Date` 等非可序列化值（确需时在进入 store 前转成普通数据）。
- reducer 必须是纯函数，不修改原 state、不做副作用、不生成随机值/时间戳；使用 Redux Toolkit + Immer 时按 Immer draft 规则写更新。
- state 保持最小且可推导：能从已有状态算出的值用 selector/派生函数，不同步拷贝；动作按“发生了什么”的事件命名（如 `cart/itemAdded`），不用 setter 风格；selector 命名为 `selectXxx` 并与所属 feature/reducer 放在一起。
- 不把所有状态都放进 Redux：局部 UI 状态留在组件/局部 store，跨组件共享再提升或放进 context/store；按业务 feature 组织代码，不按类型堆一个全局 `reducers/actions/types` 大文件。

## 7. Solid 2 与 TSX 响应式约定

- 组件是普通函数，接收只读 `props`；**不解构 props，也不在组件体里只读一次动态 prop**。在 JSX 或实际使用处的 tracking scope 中读取 `props.xxx`。
- 从 props 派生的值如需要独立身份/缓存，用 `createMemo(() => ...)`；不要把派生值写成 signal 再用 `createEffect` 拷贝同步。`createEffect` 只用于离开 Solid 响应式系统的终端副作用。
- 局部可覆盖的派生值使用 writable derivation（如 `createMemo` 的 setter）；局部状态留在组件内，只有多个组件需要时才提升或通过 provider/context 共享。
- 通过 context 传递 store/accessor 或读取函数，不传某个时刻的快照值；不把 store 的某个字段解构成常量后再分发。
- 不创建无 owner 的 signal/store/effect；在组件或响应式 root 内创建响应式原语，清理逻辑放在所属 owner 的 `onCleanup`。不在 `ref` 回调或 effect 回调里创建新的 memo/effect/root 或注册 cleanup。
- 异步数据读取用 async derivation/memo 或项目现有资源原语，不用“signal + effect + 请求状态布尔值”手工拼装；异步读取放入 `Loading`/`Errored` 边界，按区域设置边界，避免一个慢请求遮住整页；有依赖的异步读取避免串行 waterfall，能并行就并行。
- 使用 `<For>` 渲染动态列表、`<Show>` 渲染条件内容；需要检查/遍历 children 时使用 Solid 的 `children` helper，不假设 children 是普通数组。
- store 更新按 draft 原地修改需要变更的字段，不因单个字段变化替换整项对象导致 `<For>` 重建行；需要派生 store 时用 projection；除非确认响应式支持，不把 class 实例、`Map`/`Date` 直接放进 store，必要时先转普通数据结构或使用专用投影。
- 开发期启用 Solid 2 diagnostics；遇到 `STRICT_READ_UNTRACKED`、`PRIMITIVE_IN_EFFECT_CALLBACK`、`EFFECT_RELAY_TEAR`、`ASYNC_WATERFALL`、`OPTIMISTIC_REVERTED`、`GRAPH_GROWTH` 等诊断，修根因而不是压掉警告。
- **TSX 类型（Solid 2 渲染器所有权）：** `Element`、`Component`、`ParentComponent` 等渲染器中立类型从 `solid-js` 导入；不要从 `solid-js` 导入 JSX 命名空间（Solid 2 已移除）。自定义渲染器由渲染器包提供自己的 `jsx-runtime`/`jsx-dev-runtime` 类型和 `JSX` 命名空间，应用通过 `jsxImportSource` 指向该渲染器包；混用多个 JSX 实现时用文件级 `/** @jsxImportSource ... */` pragma。当前项目从 JS/JSX 迁移到 TSX 时按此规则落地，不引入 `@solidjs/web` 的 DOM 类型。

## 8. TSDoc 与注释

- 注释解释“为什么”、边界、不变量和反直觉行为，不复述代码；默认不写注释，删除过时/矛盾注释和注释掉的旧代码。
- 公共导出（`packages/`、`shared/` 及对外 API）使用 TSDoc 风格：
  - 摘要写在注释首行；需要补充细节用 `@remarks`；
  - 参数/返回值/异常用 `@param`、`@returns`、`@throws`；
  - 示例用 `@example`，相关链接用 `{@link ...}`，弃用说明用 `@deprecated`；
  - 对外发布包按需标注 `@public`/`@beta`/`@alpha`/`@internal` release tag；
  - TS 中不在 JSDoc 里写类型注释（类型由 TS 签名表达），也不写与 `override` 关键字重复的 JSDoc `@override`。
- 当前不引入 API Extractor/Rush 工具链；如果将来对外发布 API，再在所属包单独评审 API report 与 release tag 校验。

## 9. 格式与可读性

- 沿用仓库现有主流格式：2 空格缩进、双引号、语句末尾分号、Prettier 兼容的常规排版；不采用 Google/Airbnb 的单引号约定，也不为了格式重排大面积未改动的 JS/JSX。
- 首轮优先落地 TypeScript Compiler 类型检查，不新增 ESLint/Prettier 等独立工具作为门禁；需要新增格式化或 lint 工具时单开 PR 评审。后续若引入 typescript-eslint，优先评估 `no-floating-promises`、`no-misused-promises`、`await-thenable`、`ban-ts-comment`、`no-explicit-any`、`consistent-type-imports`、`no-unused-vars` 等规则，并先审计存量基线。

## 10. 检查与迁移

- 类型检查复用现有构建/测试链：`tsc --noEmit` 覆盖 `.ts`/`.tsx`/`.d.ts`，必要的 JS 通过 `@ts-check` 或 `checkJs` 纳入；现有 `tools/run-ts.mjs` 的 esbuild 执行链保留用于运行测试。
- 依赖与 import 关系按 G03 检查实际 package 和模块导入；优先使用现有工具（包括 `docs_catalog.py` 的单元检查），确有循环、跨域或生产依赖开发工具等无法表达的缺口时再引入 `dependency-cruiser`。
- 迁移分类：
  1. **自有源码：** `apps/settings-redux`、`apps/settings-solid`、`apps/solid`、`apps/uikit-showcase`、`renderers/`、`shared/`、`packages/ui-kit` 等逐步迁到 TS/TSX；
  2. **必要 JS：** 工具脚本、平台胶水和兼容入口，补 JSDoc/`.d.ts` 并接受检查；
  3. **生成/第三方/兼容样本：** 不强制改写；
  4. **`tools/node-compat` CJS：** 作为特殊兼容层单独收拢，不强行并入应用 TS 迁移。
- 大规模迁移按影响拆分成多个 PR，记录未迁移项和已知类型缺口；不能用“迁移中”作为新增未类型化代码的理由。
- 修改公共类型、协议或 `.d.ts` 后，运行相关 `npm run test:ts`、`npm run test:protocol` 或所属包测试；跨 Rust/JS 协议改动同时验证对应 Rust 侧契约测试。

### 10.1 存量分类与迁移台账（2026-12-16 审计）

`npm run typecheck` 覆盖的 TS 侧为 4877 行（含 `.d.ts` / `.d.mts` 声明）；以下为按 JS/TS 单元统计的**尚未迁移 JS/JSX 存量**（行数为粗计，不含 `tools/`、`tests/`、`platforms/`、`benchmarks/`、`crates/` 内嵌脚本与第三方/生成代码）：

| 单元 | JS/JSX 文件 | JS/JSX 行数 | TS/TSX 文件 | TS/TSX 行数 | 迁移状态 |
|---|---|---|---|---|---|
| `apps/foundation` | 0 | 0 | 6（6 个 `.tsx`） | 369 | 已迁移（第 5 批） |
| `apps/settings-redux` | 1（`store.js` 必要 JS） | 276 | 3（`App.tsx`、`main.tsx`、`store.d.ts`） | 275 | 已迁移界面/入口（第 3 批）；`store.js` 暂以 `store.d.ts` 声明接受检查 |
| `apps/settings-solid` | 0 | 0 | 2（`App.tsx`、`main.tsx`） | 346 | 已迁移（第 2 批） |
| `apps/solid` | 1（`solid-renderer.js` 入口） | 1 | 2（`App.tsx`、`main.tsx`） | 50 | 已迁移（第 1 批；`solid-renderer.js` 保留为单行 JS 再导出入口） |
| `apps/uikit-showcase` | 0 | 0 | 2（`App.tsx`、`main.tsx`） | 706 | 已迁移（第 4 批） |
| `packages/ui-kit` | 10（8 个单行入口 + `index.js` 公共 barrel + `index.jsx` 再导出） | 16 | 8（`tokens.ts` + 7 个组件 `.tsx`） | 2087 | 已迁移（第 8–15 批）；组件与 tokens 全为 TS/TSX，JS 仅保留公共入口与单行再导出 |
| `packages/cavetto-devtools-redux` | 1 | 279 | 1（`index.d.ts`） | 74 | 必要 JS + 可核查声明（不强制改写，后续评估） |
| `packages/cavetto-test-sdk` | 1（生成） | 412 | 2 | 575 | `src/index.ts` 已为 TS；`index.mjs` 为生成产物（不强制改写） |
| `renderers` | 1（`solid.js` 单行入口） | 1 | 3（`solid.ts`、`jsx-runtime.d.ts`、`jsx-dev-runtime.d.ts`） | 240 | 已迁移（第 7 批）；JSX 类型入口统一于此 |
| `shared` | 2（`scene.js` 必要 JS + `workload.js` 单行入口） | 592 | 2（`workload.ts`、`scene.d.ts`） | 155 | 部分：`workload.ts` 已迁移（第 6 批）；`scene.js` 配 `scene.d.ts` 接受检查 |
| **合计** | **17** | **1577** | **31** | **4877** | 自有源码 TS-first，存量按影响拆 PR 迁移 |

- 分类口径：自有应用/库 JS/JSX 属“待迁移”；`packages/cavetto-devtools-redux/index.js` 与 `apps/settings-redux/store.js` 属“必要 JS，已有 `.d.ts`”；`packages/cavetto-test-sdk/index.mjs` 属“由 TS 生成的发布产物”；`tools/`、`tests/`、`platforms/`、`benchmarks/` 的 JS 属“工具/平台胶水/测试脚本”；`crates/**/*.js` 属“嵌入引擎的运行时输入”；`tools/node-compat/**/*.cjs` 属“独立 CJS 兼容层”。后三类不进入本轮 JS→TS 迁移，也不计入上表。
- 未迁移项**不得标记为完成**；每个迁移批次单开 PR，并在 PR 中更新本表状态列。