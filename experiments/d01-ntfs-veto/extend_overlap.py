"""#114: interpret a peer duplicate report on one checked Ethernet connection.

This is a local explanation of a strict transport hold. No normalized stream
is returned. The caller retains the complete original TCP and iSCSI audits.
"""
import struct

from extend_evidence import require


def _sum(b):
    if len(b)%2:
        b+=b'\0'
    total=sum(struct.unpack('!%dH'%(len(b)//2),b))
    while total>>16:
        total=(total>>16)+(total&65535)
    return total


def _packet(r, tx):
    p=r['packet']
    require(type(p) is bytes and 54<=len(p)<=65535 and
            len(p)==r['original']==r['caplen'] and r['side']==('tx' if tx else 'rx')
            and p[12:15]==b'\x08\x00\x45' and p[23]==6 and
            int.from_bytes(p[20:22],'big')&0xbfff==0,'packet shape')
    ip,tcp=p[14:34],p[34:]
    total=int.from_bytes(ip[2:4],'big')
    require(total==len(p)-14 or (tx and total==0),'length')
    src,dst,seq,ack=struct.unpack_from('!HHII',tcp)
    n=tcp[12]>>4
    require(5<=n<=15 and n*4<=len(tcp) and not tcp[12]&15 and
            (dst if tx else src)==3260 and tcp[18:20]==bytes(2),'TCP')
    a=(p[6:12],ip[12:16],src)
    b=(p[:6],ip[16:20],dst)
    pseudo=ip[12:20]+struct.pack('!HH',6,len(tcp) if total else 0)
    return dict(flow=(a,b) if tx else (b,a),seq=seq,ack=ack,flags=tcp[13],
                opts=tcp[20:4*n],body=tcp[4*n:],total=total,
                checked=_sum(ip)==65535 and _sum(pseudo+tcp)==65535,
                seed=_sum(pseudo)==int.from_bytes(tcp[16:18],'big'))


def _syn(s):
    require(s['total'] and not s['body'],'SYN shape')
    opts=s['opts']
    found=set()
    while opts:
        k=opts[0]
        if k==1:
            opts=opts[1:]
            continue
        require(len(opts)>=2 and k in (2,3,4) and k not in found and
                opts[1]=={2:4,3:3,4:2}[k] and len(opts)>=opts[1],'SYN options')
        if k==2:
            require(opts[2:4]==b'\x05\xb4','different MSS')
        found.add(k)
        opts=opts[opts[1]:]
    require({2,4}<=found,'MSS or SACK negotiation')


def inspect_overlap(frames, number):
    """Check only the observed profile: consecutive large Tx, suffix Tx, Rx D-SACK."""
    require(type(number) is int and 3<=number<=len(frames)-2,'frame number')
    rows=frames[:2]+frames[number-1:number+2]
    for r,i in zip(rows,[1,2,number,number+1,number+2],strict=True):
        require(all(type(r[k]) is int and r[k]>=0 for k in
                    ('frame','group','number','appearance','tick','component','edge','caplen','original'))
                and r['frame']==i and r['appearance']==0 and r['number']==1,'packet identity')
    require(len({(r['component'],r['edge']) for r in rows})==1 and
            len({(r['group'],r['number']) for r in rows})==5 and
            all(x['tick']<y['tick'] for x,y in zip(rows,rows[1:])), 'different edge or repeated identity')
    parsed=[_packet(r,tx) for r,tx in zip(rows,(True,False,True,True,False))]
    require(len({r['flow'] for r in parsed})==1,'different flow')
    syn,reply,first,second,peer=parsed
    require(syn['flags']==2 and reply['flags']==18 and
            reply['ack']==(syn['seq']+1)&0xffffffff,'handshake')
    _syn(syn)
    _syn(reply)
    require(first['total']==0 and second['total']==1500 and
            first['flags']==second['flags']==24 and not first['opts'] and not second['opts']
            and first['seed'] and second['seed'] and first['ack']==second['ack']==peer['seq'],
            'unrecognized sender presentation')
    n=len(second['body'])
    end=(first['seq']+len(first['body']))&0xffffffff
    require(len(first['body'])>n==1460 and first['body'][-n:]==second['body'] and
            (second['seq']+n)&0xffffffff==end,'not an identical suffix')
    # RFC 2883: compare the FIRST block with the cumulative ACK in THIS segment.
    require(peer['checked'] and peer['flags']==16 and not peer['body'] and
            peer['ack']==end and peer['opts']==b'\x01\x01\x05\x0a'+struct.pack('!II',second['seq'],end),
            'missing or different peer D-SACK')
    return dict(peer_duplicate_bytes=n, sender_bytes=len(first['body']),
                peer_frame=number+2, cause=None, transport_accepted=False)
