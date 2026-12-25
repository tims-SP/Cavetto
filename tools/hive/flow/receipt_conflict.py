"""Separate the existing false positive from the proposed repair decision."""
from receipt_recipe import REV,T,R,U,PATHS,GOAL,CONTRACT,MSG,CHECKS,context,check
import receipt_recipe as base
from graph import I,Halt
from delivery import proof,Invalid

def baseline(flow):
    prior=base.baseline(flow)
    log=I/'logs/receipt-002f-compare.log'
    base.results(log)
    tags=[v for v in log.read_text().splitlines() if v.startswith(('OBSERVATION ','CROSS_RESTART ','PRE_EXIT_MATCH ','NEW_CHECK ','CHANGED_COPY '))]
    if tags!=['OBSERVATION reloaded True saved','OBSERVATION before_exit False conflict','PRE_EXIT_MATCH True',
             'OBSERVATION restarted False conflict','CROSS_RESTART True','NEW_CHECK rejected','CHANGED_COPY accepted True']:
        raise Halt('missing independent conflict snapshot')
    prior['summary']+=' 加测在最后一次重载后、应用进程仍在运行并即将退出时采集副本。副本 result 与界面明确保存冲突的回执完整匹配。重启后同路径字节相同，追加一个空格的副本则在新比较处失败。'
    prior['evidence'].append(proof(log))
    return prior

def proposal(flow,prior):
    return context(flow)+'\n'+prior['summary']+'''
当前源码缺少跨进程的文件验证。你的职责是选择下一步要实现的修复方案。保持应用逻辑、历史断言和报告字段不变。判断该以哪个时间点为准，选择比较方式和能证明亲自检查了回执的独立负例。只有当以下全部可选方案都无法解决问题时用 hold。不会因为指出现状有误而拒绝一项有效的修复方案。
仅返回 {"action":"implement|hold","reference":"original_save|confirmed_conflict_before_exit|after_restart","comparison":"bytes|json","keep_reload_check":true,"keep_journal_check":true,"control":"extra_space|different_task_only","reason":"方案为何有效及测试边界"}。'''

def transform(original,obj):
    plan=dict(obj)
    if plan.pop('action',None)!='implement' or 'reject' in plan:raise Invalid('unresolved publication proposal')
    return base.transform(original,dict(plan,reject=False))
