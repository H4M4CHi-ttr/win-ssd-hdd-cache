//! One service reset while the IO owner and the old gate survive.
//! All actions are synthetic. The fixture has no uncommitted delivery.
use super::*;
const SOURCE: Child = Source(9);
const HIT: Child = Hit(10);
const REFERENCE: u8 = 41;

struct Survivor {
    old: Option<Gate>,
    history: History,
    owner: Rc<()>,
}

impl Survivor {
    fn step(&mut self, a: Action) -> Effect {
        let e = self.old.as_mut().unwrap().step(a);
        self.history.observe(a, e).unwrap();
        e
    }
    fn complete(&mut self, owner: &Rc<()>, child: Child) -> Effect {
        if !Rc::ptr_eq(owner, &self.owner) {
            return Wait;
        }
        self.step(Terminal(child))
    }
}

fn scenario(order: &[Action]) {
    let mut service = Service::default();
    service.last += 1;
    let generation = service.last;
    let token = Rc::new(());
    let mut s = Survivor {
        old: Some(Gate::new(Fault::None)),
        history: History::default(),
        owner: token.clone(),
    };
    for a in [
        PriorSend,
        PriorDone,
        Admit(SOURCE),
        Reserve(SOURCE),
        Send(SOURCE),
        Admit(HIT),
        Reserve(HIT),
        Send(HIT),
        Hold,
        Block(REFERENCE),
    ] {
        assert_eq!(s.step(a), Accepted);
    }
    assert_eq!(
        s.step(Interrupt(Cause::ServiceExit)),
        Local(Cause::ServiceExit)
    );
    service = Service::default();
    let new_token = Rc::new(());
    assert_eq!(generation, service.last.checked_add(1).unwrap());
    for c in [SOURCE, HIT] {
        assert_eq!(s.step(CancelIo(c)), Accepted);
        assert_eq!(s.complete(&new_token, c), Wait);
    }
    assert_eq!(s.step(Flush), Accepted);
    assert_eq!(s.step(Reclaim), Wait);
    for i in 0..=order.len() {
        let pending = s.history.live().count();
        let remaining = order[i..]
            .iter()
            .filter(|a| matches!(a, Terminal(_)))
            .count();
        assert_eq!(pending, remaining);
        assert_eq!(s.step(Claim), Wait);
        assert_eq!(s.step(Forward), Wait);
        assert_eq!(s.step(Reopen(true)), Wait);
        assert!(Gate::successor(&mut s.old, false).is_none());
        let next = Gate::successor(&mut s.old, true);
        assert_eq!(
            next.is_some(),
            i == order.len(),
            "order={order:?}, prefix={i}, pending={pending}"
        );
        if let Some(mut fresh) = next {
            assert!(Gate::successor(&mut s.old, true).is_none());
            assert_eq!(fresh.step(Admit(HIT)), Wait); // no inherited hit
            for a in [Admit(SOURCE), Reserve(SOURCE), Send(SOURCE)] {
                assert_eq!(fresh.step(a), Accepted);
            }
            return;
        }
        match order[i] {
            Terminal(c) => {
                assert_eq!(s.complete(&token, c), Accepted);
                assert_eq!(s.complete(&token, c), Wait);
                assert_eq!(s.step(Publish(c)), Wait);
                if c == SOURCE {
                    assert_eq!(s.step(Reserve(Store(9))), Wait);
                }
            }
            a => assert_eq!(s.step(a), Accepted),
        }
    }
}

#[test]
fn service_reset_does_not_retire_old_io() {
    fn enumerate(a: &mut [Action], i: usize) -> usize {
        if i == a.len() {
            let pos = |op| a.iter().position(|x| *x == op).unwrap();
            if pos(Reclaim) < pos(Terminal(HIT)) {
                return 0;
            }
            scenario(a);
            return 1;
        }
        let mut n = 0;
        for j in i..a.len() {
            a.swap(i, j);
            n += enumerate(a, i + 1);
            a.swap(i, j);
        }
        n
    }
    let mut a = [
        Terminal(HIT),
        Reclaim,
        Clear(REFERENCE),
        Flushed,
        Terminal(SOURCE),
    ];
    assert_eq!(enumerate(&mut a, 0), 60);
}

#[test]
fn lost_survivor_does_not_authorize_admission() {
    assert!(Gate::successor(&mut None, true).is_none());
}
