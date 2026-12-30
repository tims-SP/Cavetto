"""Closed choices for three fields. Behavioral invariants belong in the explanation only."""
from intent_recipe import REV,PATHS,MSG,GOAL,CONTRACT,CHECKS,baseline,context,check
from intent_lab import F,R,U,T,D
from delivery import Invalid
import intent_recipe
def proposal(flow,prior):
    return prior['summary']+'\n'+flow.source(F,36,87)+flow.source(F,426,454)+flow.source(R,12,38)+flow.source(U,36,70)+'''
这是三字段的跨代生命周期判断。分别为 native_review、registrations、transfer 选择 copy 或 reset。copy 仅表示从旧的已退出挂载复制字段值到新挂载，不代表保留接口或行为。原有行为、目录、主体、快照、确认证据等不属于这三个字段；需要说明的写在 reason 内。选择安装模块、资源模块、请求表示，明确如何验证两种确认不能互用。仅返回下列字段，枚举每项只选一个；不支持时设置 reject 为 true。
{"install_owner":"upgrade|feed","request_owner":"resources|feed","payload":"typed|json","native_review":"copy|reset","registrations":"copy|reset","transfer":"copy|reset","match_installed_version":true,"separate_confirmations":true,"reject":false,"reason":"具体判据和反例"}'''
def transform(original,obj):
    required={'native_review','registrations','transfer'}
    parsed=dict(obj)
    if (set(obj)!=required|{'install_owner','request_owner','payload','match_installed_version','separate_confirmations','reject','reason'}
         or any(obj[k] not in ('copy','reset') for k in required)):raise Invalid('incomplete field assignment')
    parsed['retain']=sorted(k for k in required if obj[k]=='copy')
    parsed['clear']=sorted(k for k in required if obj[k]=='reset')
    return intent_recipe.transform(original,parsed)
