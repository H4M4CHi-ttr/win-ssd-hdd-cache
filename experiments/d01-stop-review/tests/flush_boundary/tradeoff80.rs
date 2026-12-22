//! All 12 trees were checked by Protect::add. At depth 3 the cheapest
//! keeps every old singleton. At depth 2 even the most expensive keeps none.
//! Hence the other trees cannot improve either coordinate.
use super::*;
const LIMIT: usize = 4911;
const INF: usize = usize::MAX / 2;

pub(super) fn audit(groups: &Protect) {
    frequency81::verify(groups);
    let mut dp = vec![vec![INF; 934]; 281];
    dp[0][0] = 0;
    let mut loss_first = Vec::new();
    let mut base = 0;
    let mut max_lost = 0;
    for (i, (_, old, [slow, fast])) in groups.0.iter().enumerate() {
        assert_eq!(slow.mask, *old);
        assert_eq!(fast.kept, 0);
        base += slow.cost;
        let loss = slow.kept;
        loss_first.push((loss, fast.cost as isize - slow.cost as isize));
        // Increment the improvement count backwards. No prefix is dropped
        // just because a later group could reduce the incremental cost.
        for k in (0..=i).rev() {
            for lost in 0..=max_lost {
                let prev = dp[k][lost];
                if prev == INF {
                    continue;
                }
                dp[k + 1][lost + loss] = dp[k + 1][lost + loss].min(prev + fast.cost);
                dp[k][lost] = prev + slow.cost;
            }
        }
        max_lost += loss;
    }
    assert_eq!((base, max_lost), (4887, 933));
    // Independent lower bounds ignoring respectively budget or protection.
    loss_first.sort_unstable();
    let mut cheap = loss_first.iter().map(|x| x.1).collect::<Vec<_>>();
    cheap.sort_unstable();
    let (mut lost_bound, mut cost_at_bound, mut cheapest) = (0, base as isize, base as isize);
    let mut last = None;
    let mut previous = None;
    for (k, row) in dp.iter().enumerate() {
        if k > 0 {
            lost_bound += loss_first[k - 1].0;
            cost_at_bound += loss_first[k - 1].1;
            cheapest += cheap[k - 1];
        }
        assert_eq!(row.iter().position(|&c| c != INF), Some(lost_bound));
        assert_eq!(row[lost_bound], cost_at_bound as usize);
        assert_eq!(*row.iter().min().unwrap(), cheapest as usize);
        if let Some(lost) = row.iter().position(|&c| c <= LIMIT) {
            let kept = 933 - lost;
            let cost = row[lost];
            let delta = previous.map_or(0, |(l, _)| lost - l);
            let change = previous.map_or(0, |(_, c)| cost as isize - c);
            if k > 0 {
                assert!(delta > 0);
            }
            println!(
                "TRD80,{k},{kept},{cost},{delta},{change},{cheapest},{lost_bound},{}",
                LIMIT - cost
            );
            previous = Some((lost, cost as isize));
            last = Some((k, kept, cost));
        } else {
            assert!(cheapest > LIMIT as isize);
        }
    }
    assert_eq!(last, Some((259, 126, 4911)));
}

#[path = "frequency81.rs"]
mod frequency81;
