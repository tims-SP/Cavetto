"""Foreground reviews of a single immutable Cavetto worktree using the active route."""
from graph import label,I
from model_session import provider as session
import sys,contextlib
from certify import certify

def main(argv):
    run=label(argv[0])
    session.unlock()
    try:
        with (I/'logs'/(run+'-dispatch.log')).open('a') as output,contextlib.redirect_stdout(output),contextlib.redirect_stderr(output):
            ok=certify(run,argv[1],argv[2:])
        print(run,'reviewed',bool(ok))
        return int(not ok)
    finally:session.close()

if __name__=='__main__':
    try:sys.exit(main(sys.argv[1:]))
    except Exception as exc:
        print('review interrupted',type(exc).__name__)
        sys.exit(2)
