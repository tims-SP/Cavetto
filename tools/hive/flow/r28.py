"""Design an exclusive, recoverable SDK initialization and certify the packed consumer."""
A='tools/cavetto-app.ts'
S='tests/ts/run-app-sdk.ts'
P='tools/package-sdk.mjs'
B='tools/app-build.mjs'
T='tools/tests/test_sdk_build.mjs'
D='packages/cavetto-sdk/README.md'
K='tools/sdk-package-contract.mjs'
V='tools/project-dev.mjs'
Q='packages/cavetto-sdk/package.json'
TASKS={}
init=(A,66,113)
archive=(S,526,564)
rollback=(B,137,193)
manifest=(K,1,49)
tests=(T,126,193)
def sdk(k,goal,*parts):
    TASKS[k]=(5,'M3-SDK',goal,init,*parts)
sdk('template-first','已安装包的模板临时缺失。比较预读模板与目录创建后复制的写入顺序，给出最简单的可重复红绿验收。',manifest,(P,41,63),archive)
sdk('template-empty','空模板文件在装包阶段与安装之后由谁校验？明确终端应报告什么、何时仍能保留当前目录。',manifest,(T,10,56),(P,43,61))
sdk('first-write','文件写到一半失败后如何仅撤回本轮已创建的部分？比较独占打开与写入成功后再登记的可达差异。',rollback,tests)
sdk('foreign-note','若用户在初始化期间新建了一份便笺，如何在失败收尾时避免清除？要求不能递归删除目标目录，给出测试判据。',(V,241,293),archive)
sdk('replace-user','撤回时若发现某个生成文件已被用户编辑，原始错误与保留文件应怎样体现在命令结果？只处理正常编辑协作场景。',(V,233,289),(T,156,193))
sdk('profile','解释已有空目录也不被接管的行为与失败重试契约。新设计能否用直接目录 rename 替代独占 mkdir？根据既有语义判断。',(D,1,29),archive)
sdk('error-cause','清理再度失败时，初始故障与清理故障应怎样保留？结合现有构建失败控制提出测试。',(A,144,177),tests,rollback)
sdk('temporary','临时包和目标目录可能不是同一文件系统。提出不依赖跨卷 rename、不覆盖既有目录且能恢复的最小写入策略。',rollback,archive)
sdk('manifest-last','观察安装、类型检查、构建入口，哪一个配置最合适最后发布？解释中途退出与正常错误回滚的不同范围。',(Q,1,38),(A,114,156),(D,9,41))
sdk('owner-dir','重复运行 init 指向相同目录时，两份命令中只有一份可成功。提供普通用户并发测试，验证失败方不会删掉成功方的产物。',archive,(S,18,43))
sdk('after-close','文件句柄关闭时出现错误时，在哪个阶段才能宣布创建成功？比较内置写入帮助与手工管理文件，给出能观察泄漏的验收。',rollback,tests)
sdk('short-path','相对路径含空格或中文时，工程里的 SDK 引用应如何保持可移植？设计迁移后重装与从不同工作目录初始化的检查。',(D,1,29),archive,(T,56,77))
sdk('platform-path','Windows 盘符与同盘相对位置在已有工具链有什么差异？只列有代码证据的兼容条件与待实机复测部分。',(B,12,33),(T,54,78),(D,1,34))
sdk('caller-args','参数数量错误、应用 ID 不合规、压缩包不存在这三项如何验证在任何写入前被拒绝？精简为一个表驱动操作集。',(A,1,67),(S,18,41))
sdk('read-only','已存在项目中即使文件不可读或模板缺失，是否仍应优先给出占用提示？按项目契约分析错误优先级并标出不明确处。',(D,1,38),archive)
sdk('interruption','对照正常抛错与进程被强制结束，明确哪些恢复承诺能通过 try/catch 达成、哪些不能；提出不夸大保证的文档措辞。',rollback,(D,1,46))
sdk('fixture-build','在已安装 SDK 的隔离子进程内，为一次写入失败选择稳定的本地故障注入位置。禁止占满真实磁盘、修改仓库依赖或伪造成功。',(S,17,43),archive,tests)
sdk('fixture-proof','如何证明错误来自目标文件写入阶段而非 npm、解包或 CLI 参数？要求记录具体错误并在同一路径再次初始化成功。',(S,18,43),archive)
sdk('fixture-map','失败后应检查哪些配置和源码文件的内容、存在性与原始时间戳？避免用文件个数代替用户数据保持。',archive,(S,563,604))
sdk('fixture-restart','收尾后重试成功还要补哪一个最小编译或执行步骤，才能证明新目录包含真实模板和模块？选择现有脚本中的可复用入口。',archive,(S,43,79),(S,558,588))
sdk('package-contract','装包检查已经显式覆盖 Notes 模板。判断是否还需运行期验证，避免重复验证全部能力。指出一条缺失的有效夹具。',manifest,(T,1,55),(P,40,59))
sdk('reuse-build','构建的 publish 与初始化的发布单元是否相同？判断哪些既有能力可直接复用，哪些会引入不必要的覆盖或恢复语义。',rollback,tests)
sdk('supported-output','初始化成功消息和真实安装要求是否一致？说明保持 CLI 输出兼容的最小做法和失败时应消失的文本。',(A,151,176),(D,1,35))
sdk('offline-cache','在上游依赖已缓存、SDK 来自本地压缩包的情况下，如何证明失败重试不依赖联网或已污染的项目目录？',(S,18,43),archive,(D,1,27))
sdk('release-consumer','配置中版本、permissions、存储与 TypeScript 设置分别由什么检查消费？确保原子初始化后五个生成文件和默认能力均不漂移。',(A,21,65),(A,113,144),(S,597,623))
def witness(key):
    return '04eae8fa 中 init 只接受新目录，已确认普通写入故障可能留下不完整工程。本轮限工程创建、用户资料保护、重试与真实本地安装。不要扩大到权限设计、网络或其他工具。'
