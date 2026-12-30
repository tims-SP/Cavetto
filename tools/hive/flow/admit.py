"""Trusted regression and bounded edit surface for recoverable save registration."""
from pathlib import Path
from tracks import A, P
from graph import Halt

CASE="admit"
TARGET=A
CHECK=P
FILTER="verified_or_incomplete_save_without_mounts_never_uses_ordinary_history"
RED="a live approval without signed mounts must not publish an ordinary save"
PACKAGE="cavetto-foundation-host"
MSG="fix(save): 无签名挂载时拒绝将实时确认降为普通保存"

def replace(body,old,new):
    if body.count(old)!=1: raise Halt("source drift: anchor must occur once")
    return body.replace(old,new,1)

def regression(before):
    anchor = "    #[test]\n    fn recoverable_save_requires_the_same_committed_approval_and_live_subjects()"
    fixture = Path(__file__).with_name("admit_fixture.rs").read_text()
    return replace(before,anchor,fixture+anchor)

def context(source):
    return source(A,60,124)+source(P,323,353)+source(P,749,787)+source(P,838,860)+source(P,908,940)+source(P,1030,1080)

def proposal():
    return """限定修改 register_pending_save 内部。保持普通未挂载内置保存 Ok(None) 与有挂载的配对权限检查。对于未挂载且需要注册或缺少证明，不能接受保存。只能用现有 requires_save_registration()，不能额外改变签名、存储、权限或测试。在返回 JSON 里决定以下控制流的全部分支，field missing 代表 Option::None，required 代表 Some(true)，ordinary 代表 Some(false)。early 表示先取条件再解挂载，inline 表示在缺挂载分支取条件。三个分支值只可为 deny 或 normal。输出 {"missing":"...", "required":"...", "ordinary":"...", "placement":"early 或 inline", "reason":"简短可验证依据"}。"""

def implement(before,decision):
    if [decision.get(k) for k in ("missing","required","ordinary")]!=["deny","deny","normal"]:
        raise ValueError("unapproved state table")
    old='''        let Some(mounts) = &self.signed_save else {
            return Ok(None);
        };'''
    if decision.get('placement')=='early':
        candidate=replace(before,old,'''        let required = self.access.requires_save_registration().ok_or(DENIED)?;
        let Some(mounts) = &self.signed_save else {
            return if required { Err(DENIED) } else { Ok(None) };
        };''')
        return replace(candidate,'if !self.access.requires_save_registration().ok_or(DENIED)? {','if !required {')
    if decision.get('placement')=='inline':
        return replace(before,old,'''        let Some(mounts) = &self.signed_save else {
            return match self.access.requires_save_registration() {
                Some(false) => Ok(None),
                _ => Err(DENIED),
            };
        };''')
    raise ValueError("unapproved placement")
