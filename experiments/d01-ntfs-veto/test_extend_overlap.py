"""One synthetic PktMon history. No packets sent, captured or discarded."""
from pathlib import Path
import struct
import sys
import unittest
sys.path.insert(0,str(Path(__file__).resolve().parent))
from extend_overlap import inspect_overlap


def packet(i, tx, flags, seq, ack, data=b'', opts=b'', zero=False):
    src, dst=b'\xc0\0\x02\x01',b'\xc0\0\x02\x02'
    tcp=struct.pack('!HHIIBBHHH',*( (50000,3260) if tx else (3260,50000) ),
                    seq,ack,(5+len(opts)//4)<<4,flags,100,0,0)+opts+data
    length=0 if zero else len(tcp)+20
    ip=struct.pack('!BBHHHBBH',69,0,length,i,0x4000,64,6,0)+(src+dst if tx else dst+src)
    def cksum(x):
        val=sum(struct.unpack('!%dH'%(len(x)//2),x))
        while val>65535:
            val=(val>>16)+(val&65535)
        return struct.pack('!H',val ^ 65535)
    ip=ip[:10]+cksum(ip)+ip[12:]
    pseudo=ip[12:]+struct.pack('!HH',6,0 if zero else len(tcp))
    crc=cksum(pseudo+tcp) if not tx else bytes(a^255 for a in cksum(pseudo))
    eth=(b'd'*6+b's'*6 if tx else b's'*6+b'd'*6)+b'\x08\x00'
    buf=eth+ip+tcp[:16]+crc+tcp[18:]
    return dict(packet=buf,frame=i,side='tx' if tx else 'rx',tick=10*i,group=i,
                number=1,appearance=0,component=1,edge=1,original=len(buf),caplen=len(buf))


def series():
    opts=b'\x02\x04\x05\xb4\x01\x01\x04\x02'
    return [packet(1,True,2,300,0,opts=opts),packet(2,False,18,400,301,opts=opts),
            packet(3,True,24,301,401,b'P'*6780+b'D'*1460,zero=True),
            packet(4,True,24,7081,401,b'D'*1460),
            packet(5,False,16,401,8541,opts=bytes([1,1,5,10])+struct.pack('!II',7081,8541))]


class Overlap(unittest.TestCase):
    def test_peer_reports_exact_suffix(self):
        s=series()
        report=inspect_overlap(s,3)
        self.assertEqual(report['peer_duplicate_bytes'],1460)
        self.assertIsNone(report['cause'])
        self.assertFalse(report['transport_accepted'])
        self.assertEqual(len(s),5)

    def test_no_implicit_repair_or_unrelated_ack(self):
        for i,key,bad in [(2,'original',0),(2,'side','rx'),(3,'group',3),(3,'frame',8),
                          (4,'edge',3),(4,'tick',40),(4,'appearance',2)]:
            rows=series()
            rows[i][key]=bad
            with self.assertRaises(ValueError):
                inspect_overlap(rows,3)
        for i,p in [(2,-1),(3,-1),(4,-1),(4,50),(4,14),(2,16),(3,39),(1,-1)]:
            rows=series()
            change=bytearray(rows[i]['packet'])
            change[p]^=1
            rows[i]['packet']=bytes(change)
            with self.assertRaises(ValueError):
                inspect_overlap(rows,3)
        for left,right in [(7081,8540),(7082,8541),(8541,10001)]:
            rows=series()
            rows[4]=packet(5,False,16,401,8541,opts=bytes([1,1,5,10])+struct.pack('!II',left,right))
            with self.assertRaises(ValueError):
                inspect_overlap(rows,3)


if __name__=='__main__':
    unittest.main()
