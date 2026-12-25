from pathlib import Path
import json,os,ast
d=json.loads((Path(os.environ['I'])/'review/excerpts-test-1.json').read_text())
p=Path('tests/ts/run-foundation-media.ts')
s=p.read_text()
marker="async function verifyExportRetrieval() {\n"
assert s.count(marker)==1
assert d['positive']==[k+'/excerpt-0123456789abcdef.txt' for k in ['Documents','Archive']]
assert len(d['negative'])==5
body='''  const reader = open("books");
  const copies = ["Documents/excerpt-0123456789abcdef.txt", "Archive/excerpt-0123456789abcdef.txt"];
  const otherPaths = [
    "Imports/excerpt-0123456789abcdef.txt", copies[0] + ".backup",
    "Documents/excerpt-0123456789abcde.txt", "Documents/excerpt-0123456789abcdef0.txt",
    "Documents/excerpt-0123456789ABCDEF.txt", "Documents/excerpt-0123456789abcdeg.txt",
    "Documents/books/excerpt-0123456789abcdef.txt",
  ];
  for (const path of copies) {
    await reader.load({ shelf: [], available: [...otherPaths, path] });
    await reader.click("book-exports");
    reader.rendered("Choose a saved copy to import.");
    await reader.click("book-source-pick-0");
    await reader.click("book-import", { action: "books_import", path });
  }
  reader.clean();

'''
assert all(p in body for p in d['negative'])
p.write_text(s.replace(marker,marker+body))
p=Path('tools/e2e/run-web-books.py')
s=p.read_text()
marker="    report['afterSourceRemoval']=retained\n"
assert s.count(marker)==1
body="""    # Retrieve the actual Board copy after removing its original publication.
    click('nav-books','book-exports')
    click('book-exports','book-source-pick-0',exported_path)
    click('book-source-pick-0','book-candidate',exported_path)
    click('book-import','book-status','Book imported')
    page.reload();snapshot=boot()
    click('nav-books','book-passage',source_excerpt[:20])
    library=page.evaluate('''async()=>{
      const lib=await (await import('/cavetto-foundation.js')).openLibrary();
      try{return await lib.read('books.json',null,64*1024*1024);}finally{lib.close?.();}
    }''')
    assert len(library['shelf'])==1 and library['excerpts']==stored['excerpts']
    copy=library['shelf'][0]
    assert copy['name']==exported_path and copy['revision']==exported_digest
    assert library['current']==copy['id'] and copy['id']!=stored['shelf'][0]['id']
    report['retrievedBoardCopy']={'file':copy['name'],'sha256':copy['revision']}
"""
s=s.replace(marker,marker+body);ast.parse(s);p.write_text(s)
