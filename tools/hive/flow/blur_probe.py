"""Re-measure the exact published TypeScript UI samples, including deliberately wrong channel data."""
import json,hashlib,sys
from pathlib import Path
from PIL import Image
from io import BytesIO
ROOT=Path(__file__).resolve().parent.parent/'iteration'/'logs'
def evidence():
    for folder,frame,report in (
        ('blur-7231-linux1','linux-aarch64-uikit-compositor.png','linux-aarch64-uikit-full.json'),
        ('blur-7231-web2','compositor.png','report.json')):
        directory=ROOT/folder/'effects'
        yield (folder,directory/frame,directory/report)

def experiment(phase):
    if not __debug__ or phase not in ('before','after'):raise ValueError('invalid invocation')
    sys.path.insert(0,str(Path.cwd()/'tools/e2e'))
    import effect_pixels as p
    result={}
    for folder,frame,report in evidence():
        record=json.loads(report.read_text())
        if 'os_smoke' in record:
            sample=record['os_smoke']['compositor_e2e']
            stamp=sample['screenshot']['sha256'];boxes=sample['sample_bounds']
            assert sample['rotated_hit_verified'] and sample['untransformed_decoy_missed']
            assert sample['requested_renderer']=='cpu'
            p.validate_effect_stats(sample['render_stats'],'cpu')
            p.validate_effect_stats(record['effects_frame'],'cpu')
        else:
            sample=record
            stamp=sample['captures'][frame.name];boxes=sample['bounds']
            assert sample['result']=='effects_verified' and sample['compositor']['renderer']=='cpu'
        assert hashlib.sha256(frame.read_bytes()).hexdigest()==stamp
        native=p.check_effect_pixels(frame,boxes)
        assert json.loads(json.dumps(native))==sample['samples']
        cases={}
        for key in ('content-blur-auto','backdrop-stage'):
            b=boxes[key]
            for variant,off in [('chroma',-3),('far',28)]:
                x=round(b['x']+b['width']/2+off)
                y=round(b['y']+b['height']/2)
                with Image.open(frame) as im:
                    im=im.convert('RGB')
                for a in range(x-1,x+2):
                    for t in range(y-2,y+3):
                        r,g,blue=im.getpixel((a,t))
                        rgb=(r+32,g-32,blue) if variant=='chroma' else (r-40,g-40,blue-40)
                        assert min(rgb)>=0 and max(rgb)<=255
                        im.putpixel((a,t),rgb)
                altered=BytesIO()
                im.save(altered,format='PNG')
                altered.seek(0)
                try:
                    mutated=p.check_effect_pixels(altered,boxes)
                except AssertionError as ex:
                    assert phase=='after' and key in str(ex) and ('chroma' if variant=='chroma' else 'field') in str(ex),ex
                    status='rejected'
                else:
                    assert phase=='before'
                    if variant=='chroma':assert native==mutated
                    status='accepted'
                cases[key+'-'+variant]=status
        result[folder]=dict(sha256=stamp,controls=cases,measured=native['filtered_edges'])
    return result
if __name__=='__main__':
    print(json.dumps(experiment(sys.argv[1]),sort_keys=True))
