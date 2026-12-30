"""Approved, version-pinned portfolios for product-specific work."""
import importlib,re
from assessment_gate import prepare_focus
from investigate import BASE
from collections import Counter
from portfolio import Portfolio,I
import r3,r4,r5
REGISTRY={
 'work-r33':('field-530cc50ef6-0042b034db28','530cc50ef62d252b2845bb4c369721f33c2ed53e','flow-r33-worker','r33'),
 'work-r32':('field-91ee0051fa-155a6a19a173','91ee0051fa7c056865526eacdf1649aee6b055bb','flow-r32-worker','r32'),
 'work-r31':('field-89ef4094fb-5e40e6cd56ce','89ef4094fba1a7250c86168262d4022578276f0d','flow-r31-worker','r31'),
 'work-r30':('reader-session-q1-verify','ae312ca73e72d0343738cd69c27368ca3982e114','flow-r30-worker','r30'),
 'work-r29':('project-q1-verify-r1','04eae8fabc12af2156f1f7947fdc3c1dbe459a00','flow-r29-worker','r29'),
 'work-r28':('project-q1-verify-r1','04eae8fabc12af2156f1f7947fdc3c1dbe459a00','flow-r28-worker','r28'),
 'work-r27':('project-q1-verify-r1','04eae8fabc12af2156f1f7947fdc3c1dbe459a00','flow-r27-worker','r27'),
 'work-r26':('project-q1-verify-r1','04eae8fabc12af2156f1f7947fdc3c1dbe459a00','flow-r26-worker','r26'),
 'work-r25':('field-96bc2c4be0-7e7dddd5c6ef','96bc2c4be049d825cbe68ec9698415b7c32a3b8d','flow-r25-worker','r25'),
 'work-r24':('field-6f38e25267-ae013172618e','6f38e25267839f244475edbec4153ed20a0b9b2f','flow-r24-worker','r24'),
 'work-r23':('field-6f38e25267-ae013172618e','6f38e25267839f244475edbec4153ed20a0b9b2f','flow-r23-worker','r23'),
 'work-r22':('field-002fedd36b-a3098d8bf657','002fedd36bb3627f9d93b12526e4785bc90d559a','flow-r22-worker','r22'),
 'work-r21':('field-002fedd36b-b296b27fa95e','002fedd36bb3627f9d93b12526e4785bc90d559a','flow-r21-worker','r21'),
 'work-r20':('field-8baa0518f0-14ba259faec3','8baa0518f07e22e36fcaa3d5c14c4efeb8f3f116','flow-r20-worker','r20'),
 'work-r19':('blur-q1-verify','8baa0518f07e22e36fcaa3d5c14c4efeb8f3f116','flow-r19-worker','r19'),
 'work-r18':('field-7231c6eb4a-c54fd8fa52f5','7231c6eb4a016bb20d35185b676cb3763945c366','flow-r18-worker','r18'),
 'work-r17':('field-7231c6eb4a-c54fd8fa52f5','7231c6eb4a016bb20d35185b676cb3763945c366','flow-r17-worker','r17'),
 'work-r16':('exports-q2-verify','7231c6eb4a016bb20d35185b676cb3763945c366','flow-r16-worker','r16'),
 'work-r15':('reader-q1-verify','ab7581fe6c13684101023c128afe14444c771286','flow-r15-worker','r15'),
 'work-r14':('audit-d680','d680ce6e30b23d901c4596b00697cb90a7e966e6','flow-r14-worker','r14'),
 'work-r13':('surfaces-4f49','4f49412e95e3f00062237fe2ee8db9bc84bd2856','pair-r13-worker','r13'),
 'work-r12':('books-trial','732ed6e6a5795fc7b86a559776d939f3a2cbf431','books-trial-worker','r12'),
 'work-r11':('focus-da38','da38ef8f1a431c3840844f469716630847e6bfe9','flow-r11-worker','r11'),
 'work-r10':('focus-da38','da38ef8f1a431c3840844f469716630847e6bfe9','flow-r10-worker','r10'),
 'work-r9':('focus-r8','f7012e7475ff1a1cad8b43ccbea28ec6762edd96','flow-ui-nine-worker','r9'),
 'work-r8':('focus-r8','f7012e7475ff1a1cad8b43ccbea28ec6762edd96','flow-r8-worker','r8'),
 'work-r7':('field-r4','c38a9e18aec306f98d5d33cdb2fc54f96f0bf396','flow-r7-worker','r7'),
 'work-r6':('field-r4','c38a9e18aec306f98d5d33cdb2fc54f96f0bf396','flow-r6-worker','r6'),
 'work-r5':('field-r4','c38a9e18aec306f98d5d33cdb2fc54f96f0bf396','flow-r5-worker',r5),
 'work-r3':('flow-r3','ebd96f7ee78c2a835c95bc433fd91101073e5f46','flow-r3-worker',r3),
 'work-r4':('field-r4','c38a9e18aec306f98d5d33cdb2fc54f96f0bf396','flow-r4-worker',r4)
}
def launch(name):
    repo,rev,plan,recipe=REGISTRY[name]
    # Module names come only from the local version-pinned registry.
    if isinstance(recipe,str):
        if not re.fullmatch(r'r[0-9]+',recipe):raise ValueError('unknown focus module')
        recipe=importlib.import_module(recipe)
    paths=sorted({p for risk,f,g,*parts in recipe.TASKS.values() for p,a,b in parts})
    repo=prepare_focus(repo,rev,BASE,plan,paths)
    flow=Portfolio(name,repo,rev,plan,recipe)
    flow.add()
    return flow.flow

if __name__=='__main__':
    import sys
    result=launch(sys.argv[1]).run()
    print(Counter(result.values()))
    raise SystemExit(int(set(result.values())!={'done'}))
