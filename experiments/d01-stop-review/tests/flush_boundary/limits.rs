//! Diagnostic only: keep the actual tree and all its per-item decisions fixed.
use super::*;

#[derive(Default)]
pub(super) struct Limits {
    joint: joint71::Joint,
    counts: [[[usize; 6]; 6]; 2],
    unions: [[usize; 3]; 2],
    shown: [bool; 5],
}
impl Limits {
    pub(super) fn check(
        &mut self,
        m: &Planner,
        rows: &Rows,
        lost: usize,
        target: usize,
        w: usize,
        cost: usize,
        chosen: &Tree,
        new: [u64; 6],
    ) {
        let p = m.pass | m.gap;
        let mut wanted = 0u64;
        let mut hard = 0u64;
        let mut soft = 0u64;
        for k in 0..6 {
            let bit = 1usize << k;
            let rest = lost & !bit;
            for &(s, label) in rows {
                if new[k] & (1 << s) != 0 {
                    continue;
                }
                let mut path = Vec::new();
                let mut node = 0;
                let mut prefix = 0;
                for _ in 0..3 {
                    let q = chosen.nodes[node] as usize;
                    if q == 6 {
                        break;
                    }
                    if q != k && !path.contains(&k) {
                        prefix |= 1 << q;
                    }
                    path.push(q);
                    node = 3 * node + 1 + if q == k { 2 } else { (s >> q) & 1 };
                }
                let pos = path.iter().position(|&q| q == k).unwrap();
                assert_eq!(replay(chosen, rows, lost, s, pos).0, 3);
                let opposite = rows.iter().find(|&&(t, v)| v != label && (t ^ s) == bit);
                let mut cert = None;
                let mut alt = None;
                let category = if outcome(rows, rest, s & rest) == 3 {
                    assert!(opposite.is_some());
                    hard |= 1 << s;
                    0
                } else {
                    soft |= 1 << s;
                    assert!(opposite.is_none());
                    let q = (0usize..64)
                        .filter(|&q| {
                            q & !(rest & !prefix) == 0
                                && outcome(rows, prefix | q, s & (prefix | q)) == label
                        })
                        .min_by_key(|q| q.count_ones())
                        .unwrap();
                    cert = Some(q);
                    let fits = q.count_ones() as usize <= 2 - pos;
                    // Existence for this one signature, not a runtime selector.
                    // Enforce all of 69's decisions before any dominance pruning.
                    let mut required = new;
                    required[k] |= 1 << s;
                    let choices = constrained(m, p, lost, 3, true, 0, &required);
                    if let Some(t) = choices.iter().find(|t| t.normal as usize == cost) {
                        let checked = failures(t, rows, lost);
                        for j in 0..6 {
                            assert_eq!(required[j] & !checked[j], 0);
                        }
                        assert_eq!(k, 5);
                        wanted |= 1u64 << s;
                        alt = Some(t.nodes);
                    }
                    match (fits, alt.is_some()) {
                        (true, true) => 1,
                        (true, false) => 2,
                        (false, true) => 3,
                        (false, false) => 4,
                    }
                };
                if !self.shown[category] {
                    println!(
                        "EX70 class={category} F{} lost={lost} rows={rows:?} item={k} s={s} path={path:?} prefix={prefix} opposite={opposite:?} cert={cert:?} alt={alt:?}",
                        target + 1
                    );
                    self.shown[category] = true;
                }
                self.counts[target][k][category] += w;
                self.counts[target][k][5] += w;
            }
        }
        self.joint
            .check(m, rows, lost, target, w, cost, new, wanted, chosen);
        assert_eq!(hard | soft, p & !chosen.safe);
        for (a, b) in self.unions[target]
            .iter_mut()
            .zip([hard & !soft, soft & !hard, hard & soft])
        {
            *a += w * b.count_ones() as usize;
        }
    }
    pub(super) fn report(self, old: &[[[usize; 4]; 6]; 2]) {
        self.joint.report();
        for (i, t) in self.counts.iter().enumerate() {
            assert_eq!(self.unions[i].iter().sum::<usize>(), [957554, 432390][i]);
            println!("UN70 F{} {:?}", i + 1, self.unions[i]);
            for (k, a) in t.iter().enumerate() {
                assert_eq!(a[5], old[i][k][0] - old[i][k][3]);
                assert_eq!(a[5], a[..5].iter().sum::<usize>());
                println!(
                    "LIM70,F{},{},{}",
                    i + 1,
                    k,
                    a.iter()
                        .map(|x| x.to_string())
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
        }
    }
}

#[path = "joint71.rs"]
mod joint71;
