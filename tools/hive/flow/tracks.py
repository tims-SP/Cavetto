"""Reviewed bounds for the signed save, task receipt and shared storage workstream.
All snippets come from the frozen revision. Only the controller can enlarge this set.
"""
H = "crates/cavetto-dev-host/src/desktop/"
F = "crates/cavetto-foundation-host/src/"
S = "crates/cavetto-spidermonkey/src/"
T = "crates/cavetto-core/src/tasks"
M = H+"managed/mounted.rs"
C = H+"managed/continuation.rs"
R = H+"managed/tests/continuation.rs"
D = H+"managed.rs"
A = F+"save/admission.rs"
P = F+"provider_access.rs"
U = F+"save_mounts.rs"
Q = F+"save_mounts/tests/registered.rs"
G = "crates/cavetto-capability-gateway/src/persistence.rs"
X = "packages/cavetto-sdk/src/admission-result.ts"
V = F+"save.rs"
TRACKS={
    "policy": (5,"管理器的 after_exit 是否应在重开前核对传入证明的两端？区分策略变更、单端证明和已送达后被拒绝。",
               (M,56,152),(M,202,241),(D,109,161),(M,280,316)),
    "release": (4,"退出后保留原主体与重装后拒绝旧回执的现有行为，测试是否覆盖选中第二个接收端。",
                (D,69,155),(C,119,174),(R,275,361)),
    "signal": (4,"通知处理函数返回 true 却没有同步读取时，SDK 约定和调用方是否会错误推进提交游标？",
               (S+'native/admission.rs',19,103),(X,23,70),(R,16,54),(R,328,396)),
    "twice": (4,"一次同步读取、错误游标与下一次可用通知是否互相污染？指出最小可观察反例或现有覆盖。",
              (S+'native/admission.rs',80,106),(S+'spidermonkey.rs',1100,1135),(S+'spidermonkey.rs',1310,1344),(R,302,398)),
    "decode": (4,"SDK 终态与原生回复的空值、不同 taskId、游标解码与无结果处理是否一致。",
               (X,88,212),(S+'native/admission.rs',33,113)),
    "subscriber": (3,"多监听器、dispose 和同步异常后再次监听能否恢复。按 JS API 限定可执行回归。",
                   (X,18,80),(R,16,51),(S+'spidermonkey.rs',1101,1134)),
    "pair": (5,"普通签名保存和当前配对证明在挂载缺失时的可达行为，哪一种可安全走普通保存？",
             (A,62,112),(P,324,352),(P,838,865),(P,985,1006),(Q,57,145)),
    "revoked": (5,"已授予的保存权限撤回失败时，普通与实时确认能否继续提交？给出最小回归。",
                (P,779,890),(P,970,1006),(A,68,101),(U,767,824)),
    "activate": (5,"重开后不用旧的即时确认，保留普通授权的历史。找出实际写操作前缺失的检查或说明不会误用。",
                 (P,376,456),(P,481,548),(A,62,94)),
    "invalid": (4,"origin 记录损坏、写入受阻或生存期结束时，用户在 UI 看到的反馈是否与保存结果一致？",
                (P,875,953),(Q,227,320)),
    "last": (4,"子进程大量发送多个配对后立即退出，最后一项已变更。确认现有测试的正反例缺项。",
             (M,183,243),(M,285,371)),
    "digest": (4,"同一组签名包顺序改变或重新签名后，管理器是否拒绝使用旧策略。确认可执行测试断言。",
               (M,19,90),(M,111,144),(H+'save_mounts/tests.rs',12,83)),
    "provider": (4,"两个 Files 接收者切换后的授权、撤回和保留，检查选择状态与实际主体是否一致。",
                 (P,690,751),(U,710,824)),
    "crash": (5,"桌面 Save 成功后中断，重启恢复真实测试是否保证仅发布一次，区分内容存在和来源确认。",
              ('crates/cavetto-dev-host/tests/registered_save.rs',1,132),('tools/e2e/run-linux-registered-save.py',1,115)),
    "writer": (5,"保存发布前撤回与发布完成后的终态持久化失败，能否造成成功误报或自动重复写入？",
               (V,187,338),(V,749,822)),
    "verify": (4,"终态显示前会否误将先前进程写入的同内容标记为本次成功？",
               (V,351,481),(V,797,865)),
    "reservation": (4,"任务启动中途失败时已注册游标如何处理，是否释放本次未使用预约。",
                    (A,96,146),(A,181,249),(T+'/admission.rs',171,218),(V,291,345)),
    "expiry": (4,"签名任务丢失即时确认时，读取失败会否覆盖已有进度或标识为已读取。",
               (A,144,187),(A,239,338),(Q,119,215)),
    "checkpoint": (4,"两端私有游标写入的先后顺序与重试。指定缺失回归断言如确有需要。",
                   (Q,37,170),(Q,281,362)),
    "caller": (4,"主体在写入和回执阶段发生代次切换时的用户可见行为与测试证据。",
               (C,31,129),(R,145,209),(R,264,316)),
    "interrupt": (3,"任务被明确取消后再次选择同一个保存对象，原有结果会否覆盖新 UI？",
                  (A,145,228),(V,599,689)),
    "retention": (3,"任务保留与恢复重新读取时如何区分空结果、游标未变化和过期；不要修改业务策略。",
                  (T+'.rs',665,794),(S+'native/admission.rs',24,77)),
    "compare": (4,"条件写的 expected 由谁发起、谁执行，文档对应用与宿主的描述有无偏差？",
                (G,21,126),('docs/specs/capability-and-platform.md',39,46),('apps/foundation/books.tsx',303,329)),
    "kv-write": (4,"条件保存并发写入使用相同预期值时，后写者能否检测冲突并保留第一份结果？",
                 (G,17,135),(G,221,315)),
    "cursor": (3,"阅读偏好重试时保存的原始预期值有没有跨窗口或跨文件污染？",
               ('apps/foundation/books.tsx',288,344),('apps/foundation/book-appearance.ts',1,80),('platforms/web/cavetto-foundation.js',3122,3189)),
}
