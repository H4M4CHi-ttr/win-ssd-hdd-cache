"""Metadata-free control records. No target, packet capture or driver."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from extend_media import evaluate
from extend_pair import compare
from test_extend_pair import fixture


def sample(arm):
    def state(phase):
        return ('AC3_STATE '+phase+' '+arm['session']+' 11111111-2222-3333-4444-555555555555 '
                '245 10:3:67108864:8192:512:600 '+'a'*64)
    native = dict(record_count='4', terminal_received=True, retained_records_reconciled=True)
    rows, tasks = [], []
    for i, mib in enumerate([56,60]):
        offset=mib<<20
        rows.append(dict(id=str(i+1), major=3, minor=0, control=None, status=0, information=4096,
                         submit=i*2, completion=i*2+1, length=4096, offset=offset, phase=['begin','end'][i]))
        tasks.append(dict(lun='0001000000000000', cdb='2800%08x00000800000000000000'%(offset//512),
                          first_frame=4*i+2,last_frame=4*i+4, operation='READ(10)',status=0,
                          residual_flags=0,residual=0,sense_data='',data_bytes=4096,issues=[]))
    inquiry=dict(tasks[0],operation='INQUIRY',cdb='120000002400'+'00'*10,
                 data_bytes=36,first_frame=1,last_frame=2)
    capacity=dict(tasks[0],operation='READ CAPACITY(10)',cdb='25'+'00'*15,
                  data_bytes=8,first_frame=3,last_frame=4)
    for t in tasks:
        t['first_frame']+=4
        t['last_frame']+=4
    return dict(boot=arm['boot'],session=arm['session'],role=arm['role'],
                PRE=state('PRE'),POST=state('POST'),order=list(range(1,9)),
                layout=dict(marker_offsets=[56<<20,60<<20],native=native,pairs=rows),
                boundary=dict(native=native,stop=dict(produced=4,drained=4,pending=[])),
                wire=dict(issues=[],total={'READ(10)':2,'INQUIRY':1,'READ CAPACITY(10)':1},
                          tasks=[inquiry,capacity]+tasks))


class Media(unittest.TestCase):
    def setUp(self):
        self.arm=dict(fixture(True),role='deny')

    def test_requires_independent_whole_media_and_command_audits(self):
        a=self.arm
        s=sample(a)
        self.assertTrue(evaluate(a,s)['media_unchanged'])
        self.assertTrue(compare(fixture(False),a,media=s)['deny']['media_unchanged'])
        self.assertIsNone(compare(fixture(True),a,media=s)['deny']['media_unchanged'])
        for k in s:
            short=sample(a)
            short.pop(k)
            self.assertIsNone(evaluate(a,short)['media_unchanged'],k)

    def test_unknown_commands_writes_loss_and_boundary_drift_hold(self):
        a=self.arm
        for i in (0,1):
            missing=sample(a)
            removed=missing['wire']['tasks'].pop(i)
            del missing['wire']['total'][removed['operation']]
            self.assertIsNone(evaluate(a,missing)['media_unchanged'])
        for change in [
            lambda d:d.update(order=[1,2,4,4,5,6,7,8]),
            lambda d:d.update(boot=100),
            lambda d:d.update(POST=d['POST'].replace(':8192:',':8200:')),
            lambda d:d.update(POST=d['POST'].replace('10:3:', '10:5:')),
            lambda d:d.update(POST=d['POST'].replace(a['session'],'e'*32)),
            lambda d:d['boundary']['stop'].update(pending=[3]),
            lambda d:d['layout']['pairs'][1].update(completion=1),
            lambda d:d['layout']['pairs'][1].update(status=0xc0000001),
            lambda d:d['layout']['pairs'][1].update(major=4),
            lambda d:d['layout']['pairs'][1].update(major=14,control=0x2d9404),
            lambda d:d['layout']['native'].update(terminal_received=False),
            lambda d:d['wire'].update(issues=['loss']),
            lambda d:d['wire']['tasks'].pop(),
            lambda d:d['wire']['tasks'][2].update(last_frame=11),
            lambda d:d['wire']['tasks'][2].update(lun='0000000000000000'),
            lambda d:d['wire']['tasks'][0].update(cdb='2a'+'00'*15),
            lambda d:d['wire']['tasks'][0].update(issues=['data out']),
        ]:
            altered=sample(a)
            change(altered)
            self.assertIsNone(evaluate(a,altered)['media_unchanged'])
        for major in (4,14):
            d=sample(a)
            rows=d['layout']['pairs']
            rows.append(dict(rows[0],id='3',major=major,submit=4,completion=5,phase='after',offset=0))
            d['layout']['native']['record_count']='6'
            d['boundary']['stop'].update(produced=6,drained=6)
            self.assertIsNone(evaluate(a,d)['media_unchanged'])

    def test_changed_digest_is_not_attributed_to_the_request(self):
        d=sample(self.arm)
        d['POST']=d['POST'][:-1]+'b'
        d['wire']['issues']=['mutation']
        out=compare(fixture(False),self.arm,media=d)
        self.assertTrue(out['refusal_observed'])
        self.assertIs(out['deny']['media_unchanged'],False)
        self.assertFalse(out['qualified'])


if __name__ == '__main__':
    unittest.main()
