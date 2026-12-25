from pathlib import Path
import ast
p=Path('tools/e2e/run-web-books.py')
s=p.read_text().replace('a=p.parse_args()\n','''a=p.parse_args()
# Both branches exercise a shared Board excerpt. Never report a plain TXT
# run as coverage of a requested fault or save-policy review.
a.sharing = a.sharing or a.faults or a.review_save
''')
old="""     fault('write');click('provider-books_collect-revoke','provider-access-error');restore_fault('write')
     unchanged=audit_access();assert unchanged['policy']['rules']['books_collect']['grant'] is not None
     assert unchanged['board']==source_audit['board'];page.screenshot(path=a.out/'connection-write-failure.png')
     click('provider-access-retry','provider-books_collect-status','Allowed')
"""
new="""     fault('write');click('provider-books_collect-revoke','provider-revoke-failed','Connections are paused');restore_fault('write')
     unchanged=audit_access();assert unchanged['policy']['rules']['books_collect']['grant'] is not None
     assert unchanged['board']==source_audit['board'];page.screenshot(path=a.out/'connection-write-failure.png')
     # The durable denial must override the old grant, including after restart.
     denial=page.evaluate('''async()=>{
       const lib=await (await import('/cavetto-foundation.js')).openLibrary();
       try{return await lib.read('builtin-denial-intent.json');}finally{lib.close?.();}
     }''')
     assert 'books_collect' in denial['denied']
     node('provider-books_collect-status','Not allowed')
     page.reload();snapshot=boot()
     click('nav-apps','provider-revoke-failed','Connections are paused')
     node('provider-books_collect-status','Not allowed')
     assert audit_access()['policy']==unchanged['policy']
     report['reopenedPendingRevocation']=True
"""
assert old in s
s=s.replace(old,new)
s=s.replace("     before_confirm=audit_access();", """     node('provider-books_collect-allow')
     before_confirm=audit_access();""")
s=s.replace("   assert not report['errors'],report['errors'];report['passed']=True", """   if a.faults:
    assert report['reopenedPendingRevocation']
    assert [entry['kind'] for entry in report['faults']]==['read','write','confirm-write']
   assert not report['errors'],report['errors'];report['passed']=True""")
ast.parse(s);p.write_text(s)
