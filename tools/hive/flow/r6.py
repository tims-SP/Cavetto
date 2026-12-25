from pathlib import Path
from hashlib import sha256
if sha256(Path(__file__).with_name("contrasts.py").read_bytes()).hexdigest() != "bd2f84cefdc7353f01877470a8597993d605624dac7569b6017d84c38f2996a9":raise ValueError("contrast plan changed")
from source_map import I
from contrasts import generate,witness
TASKS=generate(I/'verified/field-r4')
