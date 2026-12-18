"""Project a separately verified private export. Reads only fixed local names.
No coordination, device I/O, authorization, signature or trust decisions.
"""
from pathlib import Path
import hashlib
import json
import stat
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from extend_pair import _unique, positive, compare, receipt
from extend_evidence import require

HELD=(ValueError,KeyError,TypeError,IndexError,OverflowError,OSError,RecursionError)


def read(root, name, limit):
    p=root/name
    st=p.lstat()
    require(stat.S_ISREG(st.st_mode) and 0<st.st_size<=limit and
            not getattr(st,'st_file_attributes',0)&stat.FILE_ATTRIBUTE_REPARSE_POINT,'file')
    with p.open('rb') as f:
        b=f.read(limit+1)
    require(len(b)==st.st_size,'length')
    return b


def arm(path, role):
    root=Path(path)
    ctx=json.loads(read(root,'binding.json',65536),object_pairs_hook=_unique)
    require(type(ctx) is dict and ctx.get('role')==role,'role')
    return receipt(read(root,'app.json',16384),read(root,'controls.jsonl',1<<20),ctx),ctx


def run(args, out):
    require((len(args)==2 and args[0]=='--control') or
            (len(args)==3 and args[0]=='--compare'),'arguments')
    pos,_=arm(args[1],'pass')
    out['pass']=positive(pos)
    if not out['pass']['ready_for_comparison']:
        return 2
    if len(args)==2:
        return 4
    neg,ctx=arm(args[2],'deny')
    out.update(compare(pos,neg))
    media=Path(args[2])/'media.json'
    if 'media_sha256' in ctx or media.exists():
        data=read(Path(args[2]),'media.json',8<<20)
        require(hashlib.sha256(data).hexdigest()==ctx.get('media_sha256'),'media digest')
        out.update(compare(pos,neg,media=json.loads(data,object_pairs_hook=_unique)))
    return 4 if out['refusal_observed'] else 2


if __name__=='__main__':
    report={'qualified':False,'refusal_observed':False}
    try:
        status=run(sys.argv[1:],report)
    except HELD:
        status=2
        report['input_hold']=True
    print(json.dumps(report,sort_keys=True))
    sys.exit(status)
