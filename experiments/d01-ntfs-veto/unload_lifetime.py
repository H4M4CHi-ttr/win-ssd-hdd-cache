"""#114 offline diagnostic for a two-instance, no-EXTEND window.

Use an independently verified inventory for one guest, boot, session, ETL,
SDK projection (exit 0) and caller image. Bind both the presence and absence
of loader-expired outside this function. Never issues or licenses an unload,
an extension, a retry or a product decision. A missing edge is unobserved.
"""
from hashlib import sha256
import json
import re

from extend_evidence import require
from extend_pair import _unique, read_stream

UPPER, LOWER = 'D01Veto', 'D01Witness'
INTENT = set('Name Session Boot Frequency Intent Caller'.split())
RESULT = INTENT | {'Token','Begin','Return','HRESULT'}
EDGES = ('enter_seen','unregister_seen','teardown_seen','unregistered','end_seen')


def positive(n, limit=1<<63):
    return type(n) is int and 0<n<limit


def caller(files,name,session,boot,hz):
    intent=files.get(name+'.intent.json')
    result=files.get(name+'.result.json')
    out=dict(intent=intent is not None, begin=None, returned=False, hr=None,
             api_success=False, privilege=None, token_source=None, error=None,
             pid=None, tid=None, return_tick=None)
    if intent is None and result is None:
        return out
    if intent is None:
        require(type(result) is dict and set(result)==RESULT,'orphan result')
        intent={k:result[k] for k in INTENT}  # validate the copy, never restore the independent intent
    require(type(intent) is dict and set(intent)==INTENT and intent['Session']==session
            and intent['Caller']=='fltlib!FilterUnload' and intent['Name']==name
            and positive(intent['Boot']) and intent['Boot']==boot
            and positive(intent['Frequency']) and intent['Frequency']==hz
            and positive(intent['Intent']), 'issuer scope')
    out['intent_tick']=intent['Intent']
    if result is None:
        return out
    require(type(result) is dict and set(result)==RESULT and
            all(type(result[k]) is type(v) and result[k]==v for k,v in intent.items()),'intent mismatch')
    token=result['Token']
    begin,finished,hr=result['Begin'],result['Return'],result['HRESULT']
    if begin is None:
        require(token is finished is hr is None,'partial precheck')
        return out
    require(positive(begin) and intent['Intent']<begin,'issuer begin')
    if token is not None:
        require(type(token) is dict and set(token)=={'Pid','Tid','Sample','State','Source','Error'}
            and all(positive(token[k],1<<32) for k in ('Pid','Tid'))
            and token['Source'] in ('thread','process')
            and token['State'] in ('enabled','disabled','absent','unknown')
            and type(token['Error']) is int and 0<=token['Error']<1<<32
            and (token['State']=='unknown' or token['Error']==0)
            and positive(token['Sample'])
            and intent['Intent']<token['Sample']<=begin,'caller snapshot')
        out.update(privilege=token['State'],token_source=token['Source'],
                   pid=token['Pid'],tid=token['Tid'],error=token['Error'])
    if finished is None:
        require(hr is None,'code without return')
    else:
        require(positive(finished) and begin<=finished and type(hr) is str and
                re.fullmatch(r'0x[0-9A-F]{8}',hr),'missing HRESULT or impossible return')
    out.update(begin=begin,returned=finished is not None,return_tick=finished,hr=hr,
               api_success=hr=='0x00000000')
    return out


def callbacks(rows,role,out):
    # Per-provider sequence, not the incidental inter-CPU ETL delivery order.
    lane=sorted((r for r in rows if r['id']==role),key=lambda r:r['seq'])
    require(len(lane)<=7,'unexpected callback in no-control window')
    for i,r in enumerate(lane):
        require((r['kind'],r['code'])==((1,0),(2,0),(7,0),(8,0),(5,2),(9,0),(6,0))[i]
                and r['seq']==i+1 and positive(r['tick'])
                and (not i or lane[i-1]['tick']<=r['tick'])
                and all(positive(r[k],1<<32) for k in ('pid','tid'))
                and (r['version'],r['size'],r['lost'],r['minor'],r['declared'],r['status'])
                ==(2,32,0,0,0,0),'wrong callback lifecycle')
    out['enclosed']=bool(len(lane)==7 and out['begin'] and out['returned'] and
                         out['begin']<lane[2]['tick']<=lane[-1]['tick']<out['return_tick'])
    out['edges']=[(r['kind'],r['tick']) for r in lane]
    out.update({key:len(lane)>i for i,key in enumerate(EDGES,2)})
    return lane[1]['tick'] if len(lane)>=2 else None


def position(watch,out):
    if not watch or not out['begin']:
        return 'unknown'
    tick=watch['Tick']
    if tick in (out['begin'],out['return_tick']):
        return 'ambiguous'
    if tick<out['begin']:
        return 'before_begin'
    if not out['returned']:
        return 'after_begin_only'
    return 'inside' if tick<out['return_tick'] else 'after_return'


def inspect_lifetime(files,manifest,*,session,boot,role,expired,frequency=None):
    """Unsealed ETL is not an empty projection. Use the external QPC rate if absent."""
    allowed={'controls.jsonl','unload-watch.json'}|{
        name+'.'+kind+'.json' for name in (UPPER,LOWER) for kind in ('intent','result')}
    require(type(files) is dict and type(manifest) is dict and
            files and set(files)==set(manifest) and set(files)<=allowed
            and type(session) is str and re.fullmatch('[0-9a-f]{32}',session) and int(session,16)
            and positive(boot) and role in ('deny','pass') and type(expired) is bool,'scope')
    for n,data in files.items():
        require(type(data) is bytes and len(data)<=(1<<20 if n=='controls.jsonl' else 4096)
                and sha256(data).hexdigest()==manifest[n],'altered projection')
    projected='controls.jsonl' in files
    if projected:
        hz,rows=read_stream(files['controls.jsonl'])
        require(frequency is None or (positive(frequency) and frequency==hz),'conflicting clocks')
    else:
        require(positive(frequency,1<<32),'independent frequency required')
        hz,rows=frequency,[]
    pair={UPPER:6 if role=='pass' else 4,LOWER:5}
    require(all(r['id'] in pair.values() for r in rows),'different role')
    docs={}
    for n,v in files.items():
        if n=='controls.jsonl':
            continue
        try:
            obj=json.loads(v,object_pairs_hook=_unique)
            docs[n]=obj if type(obj) is dict else {}
        except (ValueError,RecursionError):
            docs[n]={}  # malformed (not missing) receipt
    watch=docs.get('unload-watch.json')
    watch_fault=False
    if watch is not None and not (
                set(watch)=={'Session','Frequency','Tick','Reason','Closed','WireBytes'}
                and watch['Session']==session and positive(watch['Frequency']) and watch['Frequency']==hz
                and positive(watch['Tick']) and type(watch['Closed']) is bool
                and watch['Reason'] in ('size','deadline','error','release')
                and type(watch['WireBytes']) is int and 0<=watch['WireBytes']<1<<63
                and (watch['Reason']=='size')==(watch['WireBytes']>68<<20)):
        watch,watch_fault=None,True
    report=dict(qualified=False,watch=watch,expired=expired,projected=projected,watch_fault=watch_fault)
    binding={}
    for name,provider in pair.items():
        faults=[]
        try:
            out=caller(docs,name,session,boot,hz)
        except ValueError:
            faults.append('caller')
            out=caller({},name,session,boot,hz)
        try:
            binding[name]=callbacks(rows,provider,out)
        except ValueError:
            faults.append('callback')
        if not projected or 'callback' in faults:
            out.update(dict.fromkeys(EDGES))
            out['edges']=None
            out['enclosed']=False
        out['faults']=faults
        out['watch']=position(watch,out)
        report[name]=out
    u,l=report[UPPER],report[LOWER]
    report['paired_release']=bool(
        projected and not expired and watch and watch['Closed'] and watch['Reason']=='release'
        and all(not x['faults'] and x['intent'] and x['api_success'] and x['enclosed']
                and x['privilege'] not in (None,'unknown')
                and x['watch']=='after_return' for x in (u,l))
        and u['pid']==l['pid'] and binding[LOWER]<binding[UPPER]<u['intent_tick']
        and u['return_tick']<l['intent_tick'])
    return report


def diagnose(files,manifest,**scope):
    """Strict input check. For incomplete or conflicting channels use inspect_lifetime."""
    report=inspect_lifetime(files,manifest,**scope)
    require(not report['watch_fault'] and not report[UPPER]['faults'] and
            not report[LOWER]['faults'],'inconsistent receipt')
    return report
