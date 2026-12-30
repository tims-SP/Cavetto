"""Separate the location of a code change from the origin of the target ABI."""
from preview_recipe import GOAL,CONTRACT,MSG,CHECKS,baseline,context,check,REV,PATHS,Invalid
from preview_recipe import transform as apply_change

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
核实两个实际缺口、静态站点与 Preview 入口。请区分两个独立问题。
edit_scope 表示由哪里实现修复。packager 表示只修改打包工具和回归，bridge 表示修改桥接程序本身。
platform 表示发布说明的架构从哪里读取。bridge 表示随包桥接二进制，packager 表示运行打包脚本机器的宿主架构。二者可能不同。
runtime 表示两个入口的运行时清单是否共用，preview_ui_only 表示只有 Preview 使用启动页。
仅返回 {"missing":["模块短名"],"runtime":"shared 或 duplicate","edit_scope":"bridge 或 packager","platform":"bridge 或 packager","preview_ui_only":true,"reject":false,"reason":"给出依据、冲突及必要测试"}。有冲突应 reject=true。'''

def transform(original,decision):
    if decision.get('edit_scope')!='packager':raise Invalid('changes outside packaging boundary')
    return apply_change(original,decision)
