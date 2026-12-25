"""Reuse the existing package_web allowlist. The governance helper remains untouched."""
from bridge_trial import PATHS,CORE,INTERACTIVE,TEST,REV,revised,replace
from preview_recipe import GOAL,MSG,CHECKS,context,baseline
from preview_choice import proposal
from preview_assets import SOURCES,test_cases
from delivery import Invalid
from bridge_live import validate
import preview_recipe

CONTRACT=preview_recipe.CONTRACT+' 只改 package_core、package_interactive 和对应交互测试。现有 package_web.MODULES 即静态站点运行时清单，沿用其公开常量，保留 Preview 专属入口。不得更改治理文件 rune_web_assets 或静态站点打包器。'
def transform(original,decision):
    if (decision.get('edit_scope')!='packager' or set(decision.get('missing',[]))!=set(SOURCES) or
        decision.get('runtime')!='shared' or decision.get('platform')!='bridge' or
        decision.get('preview_ui_only') is not True or decision.get('reject') is not False):
        raise Invalid('incompatible asset or platform decision')
    new=revised(original)
    new[TEST]=test_cases(new[TEST])
    src=new[CORE]
    for prefix in ('.',''):
        before=f'    from {prefix}rune_web_assets import copy_rune_assets, video_assets'
        src=replace(src,before,f'    from {prefix}package_web import MODULES as WEB_MODULES\n'+before)
    new[CORE]=replace(src,'''WEB_ASSETS = ("foundation.js", "local-file.js", "video.js", "video-static.js", "video-worker.js",
              "web-runtime.html", "web-runtime.js", "spidermonkey.js",
              "spidermonkey-worker.js", "wasi.js")''','''# Web Preview loads the same Foundation modules as the static site.
WEB_ASSETS = tuple(name + ".js" for name in WEB_MODULES) + ("web-runtime.html", "web-runtime.js")''')
    return new

def check(flow,ctx):
    if ctx.name=='launch':
        return validate(flow.stage,flow.revision,'kit-'+ctx.token,compiled=True,allowed=PATHS)
    return preview_recipe.check(flow,ctx)
