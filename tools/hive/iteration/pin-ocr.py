from pathlib import Path
import sys,os
from PIL import Image
sys.path.insert(0,'/next/tools/e2e')
from project_x11 import ocr
from manager_x11 import button_text,words
points=[
("Apps",(326,9,423,47)),
("Choose org.example.archive",(374,230,585,260)),
("Review org.example.archive",(739,326,926,357)),
("Allow saving",(119,434,221,470)),
("Review access",(818,274,926,308)),
("Allow sharing",(118,382,230,420)),
("Home",(218,8,318,48)),
("Reader",(65,158,173,194)),
("Add to board",(844,251,941,282)),
("Save as",(424,205,509,243)),
("Documents",(32,230,130,269)),
("Show receipt",(156,195,253,225)),
("Activity",(431,8,530,48)),
("Activity",(431,8,530,48)),
("Open Files",(34,218,126,257)),
]
p=Path('/tmp/pincrash1')
for i,(name,box) in zip([*range(13),14,15],points):
 im=Image.open(next(p.glob(f'{i:02d}-*.png'))).convert('RGB')
 text=ocr(button_text(im,box),os.environ,7)
 print(i,name,repr(text[:60]),words(text)==words(name))
