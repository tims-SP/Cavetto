"""Short isolated stress harness. Start and stop a bounded CPU/IO task with the window suite."""
import os, sys, tempfile, time, multiprocessing as mp, subprocess
from pathlib import Path
def work(root, go, stop):
    block=bytearray(b'D'*(48<<20))
    path=root/'load.bin'
    with path.open('w+b',buffering=0) as stream:
        wrote=0
        start=time.process_time()
        n=0
        while not stop.is_set():
            # Scan allocated resident pages, overwrite a fixed 1 MiB temporary file.
            n += sum(block)
            stream.seek(0)
            wrote+=stream.write(memoryview(block)[:1<<20])
            os.fsync(stream.fileno())
            if wrote>0:
                go.set()
    print('pressure: allocated 48 MiB, scanned',n//68,'bytes, fsynced',wrote,'bytes, worker cpu',round(time.process_time()-start,3),'s', flush=True)
    if wrote < 2<<20: raise RuntimeError('insufficient overlap')
if __name__=='__main__':
    assert os.geteuid()!=0 and os.environ['HOME'].startswith('/tmp/')
    allowed=sorted(os.sched_getaffinity(0))
    os.sched_setaffinity(0,{allowed[0]})
    with tempfile.TemporaryDirectory() as td:
        go,stop=mp.Event(),mp.Event()
        process=mp.Process(target=work,args=(Path(td),go,stop))
        process.start()
        try:
            assert go.wait(15)
            begin=time.monotonic()
            subprocess.run(sys.argv[1:],check=True)
            print('test elapsed',round(time.monotonic()-begin,3),'s; single shared core',allowed[0])
        finally:
            stop.set()
            process.join(8)
            if process.is_alive():
                process.terminate()
                process.join(5)
            assert process.exitcode==0
