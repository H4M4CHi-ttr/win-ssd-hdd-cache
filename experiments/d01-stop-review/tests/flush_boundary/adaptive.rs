//! Bounded synthetic decision tree. One bit per concrete application history.
//! Outcomes are paired only within the same history, never copied across cuts.
use super::*;
type Pool = u128;
type Cache = BTreeMap<(Pool, u8), Option<(u32, usize)>>;
struct Model {
    yes: [Pool; 6],
    pass: [Pool; 2],
}
impl Model {
    fn split(&self, p: Pool, k: usize) -> [Pool; 2] {
        [p & !self.yes[k], p & self.yes[k]]
    }
    fn observe(&self, p: Pool, k: usize, v: Option<bool>) -> Pool {
        v.map_or(p, |b| self.split(p, k)[b as usize])
    }
    // A missing answer retains all worlds. Zero worlds is inconsistent.
    fn outcome(&self, p: Pool) -> Option<[Option<bool>; 2]> {
        if p == 0 {
            return None;
        }
        Some(self.pass.map(|set| {
            if p & set == p {
                Some(true)
            } else if p & set == 0 {
                Some(false)
            } else {
                None
            }
        }))
    }
    fn settled(&self, p: Pool) -> bool {
        self.outcome(p)
            .is_some_and(|pair| pair.iter().all(Option::is_some))
    }

    // Try every informative comparison and both answers. With a fixed
    // depth budget minimize total cost, counting each concrete order once.
    fn plan(&self, p: Pool, d: u8, memo: &mut Cache) -> Option<(u32, usize)> {
        if self.settled(p) {
            return Some((0, 6));
        }
        if p == 0 || d == 0 {
            return None;
        }
        if let Some(&v) = memo.get(&(p, d)) {
            return v;
        }
        let mut best = None;
        for k in 0..6 {
            let [a, b] = self.split(p, k);
            if a == 0 || b == 0 {
                continue;
            }
            if let (Some((ca, _)), Some((cb, _))) =
                (self.plan(a, d - 1, memo), self.plan(b, d - 1, memo))
            {
                let cost = (p.count_ones() + ca + cb, k);
                best = Some(best.map_or(cost, |old| cost.min(old)));
            }
        }
        memo.insert((p, d), best);
        best
    }

    // Stronger control than always collecting the full fixed set: fixed
    // priority, skipping implied comparisons and stopping as soon as unique.
    fn fixed_cost(&self, p: Pool, keys: &[usize]) -> u32 {
        if self.settled(p) {
            return 0;
        }
        let (k, tail) = keys.split_first().expect("insufficient fixed set");
        let [a, b] = self.split(p, *k);
        if a == 0 || b == 0 {
            return self.fixed_cost(p, tail);
        }
        p.count_ones() + self.fixed_cost(a, tail) + self.fixed_cost(b, tail)
    }
    fn best_fixed(&self, p: Pool, keys: &mut [usize], n: usize) -> u32 {
        if n == keys.len() {
            return self.fixed_cost(p, keys);
        }
        let mut best = u32::MAX;
        for j in n..keys.len() {
            keys.swap(j, n);
            best = best.min(self.best_fixed(p, keys, n + 1));
            keys.swap(j, n);
        }
        best
    }
}

#[test]
fn missing_is_not_the_opposite_direction() {
    let m = Model {
        yes: [1, 3, 3, 3, 3, 3],
        pass: [1, 3],
    };
    let p = m.observe(3, 0, None);
    assert_eq!(m.outcome(p), Some([None, Some(true)]));
    assert_eq!(
        m.outcome(m.observe(p, 0, Some(false))),
        Some([Some(false), Some(true)])
    );
    assert_eq!(
        m.outcome(m.observe(p, 0, Some(true))),
        Some([Some(true), Some(true)])
    );
    assert_eq!(m.outcome(m.observe(p, 1, Some(false))), None);
}

pub(super) fn compare(key: (usize, usize), cases: &[(usize, u8)], fixed: usize) {
    let n = cases.len();
    assert!((2..=120).contains(&n));
    let root = (1u128 << n) - 1;
    let mut m = Model {
        yes: [0; 6],
        pass: [0; 2],
    };
    for (i, &(sig, result)) in cases.iter().enumerate() {
        for k in 0..6 {
            if sig & (1 << k) != 0 {
                m.yes[k] |= 1 << i;
            }
        }
        for f in 0..2 {
            if result & (1 << f) != 0 {
                m.pass[f] |= 1 << i;
            }
        }
    }
    let fixed_n = fixed.count_ones() as u8;
    let mut keys: Vec<_> = (0..6).filter(|k| fixed & (1 << k) != 0).collect();
    let fixed_early = m.best_fixed(root, &mut keys, 0);
    let mut memo = Cache::new();
    let (depth, (cost, first)) = (1..=fixed_n)
        .find_map(|d| m.plan(root, d, &mut memo).map(|plan| (d, plan)))
        .unwrap();
    let (fewest, alt_first) = m.plan(root, fixed_n, &mut memo).unwrap();
    assert!(fewest <= fixed_early && fixed_early <= fixed_n as u32 * n as u32);
    assert!(fewest <= cost && cost <= fixed_n as u32 * n as u32);
    if depth == fixed_n {
        assert_eq!(cost, fewest);
    }
    let mut alt_max = 0;
    let mut alt_total = 0;
    for &(sig, result) in cases {
        let mut p = root;
        let mut d = fixed_n;
        while !m.settled(p) {
            let (_, k) = m.plan(p, d, &mut memo).unwrap();
            p = m.observe(p, k, Some(sig & (1 << k) != 0));
            d -= 1;
        }
        assert_eq!(
            m.outcome(p),
            Some([Some(result & 1 != 0), Some(result & 2 != 0)])
        );
        alt_max = alt_max.max(fixed_n - d);
        alt_total += (fixed_n - d) as u32;
    }
    assert_eq!(alt_total, fewest);
    assert_eq!(m.outcome(root), Some([None, None]));
    let mut next = [String::new(), String::new()];
    for (direction, child) in m.split(root, first).into_iter().enumerate() {
        assert_ne!(child, 0);
        let (_, k) = m.plan(child, depth - 1, &mut memo).unwrap();
        next[direction] = if k == 6 {
            "done".into()
        } else {
            KEYS[k].into()
        };
    }
    fallback::multiple_loss::compare_loss(key, cases, &m, root, first);
    let mut fallback_stats = fallback::Stats::default();
    let mut histogram = [0usize; 7];
    let mut missing = [0usize; 3];
    for &(sig, result) in cases {
        let mut p = root;
        let mut d = depth;
        let mut used = 0;
        while !m.settled(p) {
            let (_, k) = m.plan(p, d, &mut memo).unwrap();
            assert!(k < 6 && used & (1 << k) == 0);
            used |= 1 << k;
            fallback_stats.check(&m, cases, p, k, used, sig);
            let absent = m.observe(p, k, None);
            assert_eq!(absent, p);
            let unresolved = m.outcome(absent).unwrap();
            assert!(unresolved.contains(&None));
            missing[match unresolved {
                [None, None] => 0,
                [None, Some(_)] => 1,
                [Some(_), None] => 2,
                _ => unreachable!(),
            }] += 1;
            p = m.observe(p, k, Some(sig & (1 << k) != 0));
            assert_ne!(p, 0);
            d -= 1;
        }
        assert_eq!(
            m.outcome(p),
            Some([Some(result & 1 != 0), Some(result & 2 != 0)])
        );
        histogram[(depth - d) as usize] += 1;
    }
    fallback_stats.report(key, first, n, cost);
    assert_ne!(histogram[depth as usize], 0);
    assert_eq!(
        histogram
            .iter()
            .enumerate()
            .map(|(k, &v)| k * v)
            .sum::<usize>(),
        cost as usize
    );
    assert_eq!(missing.iter().sum::<usize>(), cost as usize);
    println!(
        "TREE50,{fewest},{alt_max},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
        KEYS[alt_first],
        key.0,
        key.1,
        n,
        label(fixed),
        fixed_n,
        depth,
        KEYS[first],
        next[1],
        next[0],
        n * fixed_n as usize,
        fixed_early,
        cost,
        histogram[1],
        histogram[2],
        histogram[3],
        histogram[4],
        histogram[5],
        missing[0],
        missing[1],
        missing[2]
    );
}

#[path = "fallback.rs"]
mod fallback;
