"""Read-only verification of evidence and input budgets for private delivery recipes."""
from tree_paths import checkout_root
import registration_recipe,reader_session_recipe
from workshop import Workshop
from delivery import verify_all,git,regular
from additions import creates
from investigate import check_context
from graph import I,Halt
from pathlib import Path

def test(recipe,stage,diff):
    obj=Workshop.__new__(Workshop)
    obj.stage=checkout_root(I)/stage
    obj.revision=recipe.ANCHOR
    if git(obj.stage,'status','--porcelain'):raise Halt('private experiment active')
    obj.original={k:regular(obj.stage/k,obj.stage) for k in recipe.PATHS}
    obj.original.update(dict.fromkeys(creates(recipe),''))
    data=recipe.baseline(obj)
    verify_all(data)
    p=recipe.GOAL+'\n'+recipe.CONTRACT+'\n'+recipe.proposal(obj,data)
    q=(I/'logs'/diff).read_text()+recipe.context(obj)
    check_context(p+' '*2048,'develop')
    check_context(q+' '*9000,'review')
    print(recipe.__name__,len(p.encode()),len(q.encode()),len(data['evidence']))
if __name__=='__main__':
    test(registration_recipe,'registration-lab','registration-private-c.patch')
    test(reader_session_recipe,'reader-session-lab','reader-session-b.patch')
