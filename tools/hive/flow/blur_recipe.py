"""Validate both chroma and field luminance in the shared showcase pixel oracle."""
from graph import I,Halt
from delivery import Invalid,replace,proof,git
import json,sys,subprocess as sp
import blur_probe as lab
from pathlib import Path
REV='7231c6eb4a016bb20d35185b676cb3763945c366'
PIXEL='tools/e2e/effect_pixels.py'
TEST='tools/tests/test_xvfb_renderer.py'
PATHS=(PIXEL,TEST)
MSG='test(renderer): reject tinted blur seams and dimmed fields in captured Rune frames'
GOAL='在 Linux 与 Web Preview 共享的 1x UI Kit 灰阶演示里，拒绝均值未变但接缝偏色，以及远端色阶明显偏离同帧清晰参照的错误截图。'
CONTRACT='FTR-SCN-006 / G4 G5 G6。工具层限于 effect_pixels 的现有灰阶样本和 test_xvfb_renderer。保留历史报告格式、锐边和模糊对比、透明度、旋转、命中、真实路径的全部原有验收。不修改应用、渲染器、能力标记、历史证据或平台支持声明。'
CHECKS={'captured':(),'regression':()}

def baseline(flow):
    prior=I/'logs/blur-7231-prior2.json'
    files=[prior]
    for _,frame,report in lab.evidence():files.extend((frame,report))
    data=json.loads(sp.check_output([sys.executable,'-B',lab.__file__,'before'],cwd=flow.stage,timeout=32))
    if json.loads(prior.read_text())!=data or len(data)!=2 or not all(
        len(v['controls'])==4 and set(v['controls'].values())=={'accepted'} for v in data.values()):
        raise Halt('negative controls not reproduced')
    return dict(summary='Linux arm64 X11 CPU 和 Chromium Web Preview CPU 同版各一张。原图通过，同帧清晰参照对比 224。两类模糊接缝 -3px 红加32绿减32，或 +28px 远场三通道均减40。旧版八个错误均放行，偏色时完整报告相同。历史 CPU/GPU 与当前样本的灰阶通道测量相等，远场偏差不超过 1 个色阶。仅 1x。',evidence=list(map(proof,files)))

def context(flow):
    return flow.source(PIXEL,24,69)+flow.source(TEST,1,33)+flow.source('apps/uikit-showcase/App.tsx',647,676)
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
选择补充的必要判断。要检查的图层数组 layers 使用真实 id 去掉 compositor- 前缀。chroma 填 rgb_spread 或 mean，field 填 same_frame 或 fixed，sides 填 left、right 或 both。需要拒绝旧版会通过的反例，说明校验两种模糊时怎样避免把带色物体误判为灰阶，保留报告。只返回 {"layers":[],"chroma":"","field":"","sides":"","keep_receipt":true,"reason":"具体原因","reject":false}。如证据不支持改动则 reject 为 true。'''

def transform(original,obj):
    if (sorted(obj.get('layers',[]))!=['backdrop-stage','content-blur-auto'] or obj.get('chroma')!='rgb_spread' or
        obj.get('field')!='same_frame' or obj.get('sides')!='both' or obj.get('reject') is not False
        or obj.get('keep_receipt') is not True or not obj.get('reason')):
        raise Invalid('incomplete color controls')
    marker='        edges[name] = {"near": near, "far": far}'
    guard='''        # Both panels repeat the same grayscale split. Contrast alone
        # averages away a channel swap and can hide a dimmed outer field.
        for side in (-1, 1):
            seam = sample(name, side * 3)
            assert max(seam) - min(seam) <= 5, (name, "seam chroma", side, seam)
            field = sample(name, side * 28)
            reference = sample("crisp-sibling", side * 28)
            assert max(abs(a - b) for a, b in zip(field, reference)) <= 12, (name, "field", side, field, reference)
'''
    pix=replace(original[PIXEL],marker,guard+marker)
    test=replace(original[TEST],'import zipfile\n','import zipfile\n\nfrom PIL import Image\n')
    before='    def test_offline_gate_replays_pixels_and_rejects_stale_or_relabelled_captures(self):'
    new='''    def test_blur_requires_neutral_seams_and_preserved_fields(self):
        source = Path(__file__).resolve().parents[2] / "docs/evidence/rune-linux-2026-12-19/effects"
        boxes = json.loads((source / "cpu.json").read_text())["boxes"]
        with Image.open(source / "cpu-before.png") as image:
            original = image.convert("RGB")
        for name in ("content-blur-auto", "backdrop-stage"):
            box = boxes[name]
            y = round(box["y"] + box["height"] / 2)
            for side in (-1, 1):
                # Keep mean seam intensity or sufficient far contrast.
                for offset, error in ((3, "seam chroma"), (28, "field")):
                    with self.subTest(layer=name, side=side, damage=error):
                        frame = original.copy()
                        x = round(box["x"] + box["width"] / 2 + side * offset)
                        r, g, b = frame.getpixel((x, y))
                        if offset == 3:
                            color = (r + 32, g - 32, b)
                        else:
                            color = tuple(c - side * 40 for c in (r, g, b))
                        frame.paste(color, (x - 1, y - 2, x + 2, y + 3))
                        data = io.BytesIO()
                        frame.save(data, format="PNG")
                        data.seek(0)
                        with self.assertRaisesRegex(AssertionError, error):
                            x11.check_effect_pixels(data, boxes)

'''
    return {PIXEL:pix,TEST:replace(test,before,new+before)}

def check(flow,ctx):
    if ctx.name=='captured':
        rc,log=flow.execute(ctx,[sys.executable,'-B',lab.__file__,'after'])
        if rc:raise Halt('capture replay failed '+log.name)
        data=json.loads(log.read_text())
        prior=json.loads((I/'logs/blur-7231-prior2.json').read_text())
        if prior.keys()!=data.keys():raise Halt('incomplete receipts')
        for key,row in data.items():
            if (prior[key]['sha256']!=row['sha256'] or prior[key]['measured']!=row['measured'] or
                row['controls'].keys()!=prior[key]['controls'].keys() or set(row['controls'].values())!={'rejected'}):
                raise Halt('wrong capture outcome')
        summary={'replayed':list(data),'accepted_unchanged':2,'negative_rejections':8}
    else:
        rc,log=flow.execute(ctx,[sys.executable,'-B','-m','unittest','-v','tools.tests.test_xvfb_renderer','tools.tests.test_surface_effects'])
        data=log.read_text()
        if (rc or 'test_blur_requires_neutral_seams_and_preserved_fields' not in data or
            'test_independent_rune_captures_before_and_after_xtest' not in data or not data.rstrip().endswith('OK')):
            raise Halt('pixel regression failed '+log.name)
        summary={'tests':data.strip().splitlines()[-3],'checks':'historical CPU/GPU + negative fixtures + existing surface probes'}
    return dict(passed=True,summary=summary,evidence=[proof(log)])
