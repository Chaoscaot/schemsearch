use super::{
    boxsum,
    kernel::Code,
    prepare::PAD,
    tuning::{Filter, Order, Scan},
    Grid,
};
use crate::{Match, SearchBehavior};

pub(super) struct Plan<'a, C> {
    pub grid: &'a Grid,
    pub data: &'a [C],
    pub offsets: Vec<usize>,
    pub targets: Vec<C>,
    pub guaranteed: i32,
    pub limit: u32,
    pub candidates: Option<Vec<bool>>,
}

pub(super) fn execute<C: Code>(
    g: &Grid,
    data: &[C],
    hist: &[usize],
    pattern: &[u32],
    air: u32,
    b: SearchBehavior,
    scan: Scan<'_>,
) -> Result<Vec<Match>, String> {
    let t = scan.tuning;
    let n = pattern.len().min(g.p.volume());
    let mut offsets = Vec::with_capacity(n);
    let mut targets = Vec::with_capacity(n);
    let mut counts = vec![0usize; hist.len()];
    let mut guaranteed = 0;
    let eq = b.ignore_air;
    for (i, &code) in pattern[..n].iter().enumerate() {
        // With both flags set no compared pair can differ.
        if (eq && code == air) || (b.air_as_any && code != air) {
            continue;
        }
        let target = if eq { air } else { code };
        if t.bounds && hist[target as usize] == 0 {
            if !eq {
                guaranteed += 1;
                if guaranteed >= g.skip {
                    return Ok(vec![]);
                }
            }
            continue;
        }
        counts[target as usize] += 1;
        let row = i / g.p.w;
        offsets.push(g.s.index(i % g.p.w, row / g.p.l, row % g.p.l));
        targets.push(C::from_code(target));
    }
    let limit = (g.skip - guaranteed) as usize;
    let probes = offsets.len();
    if t.bounds && !eq {
        // Each probe uses a distinct schematic voxel. The global supply
        // of a code bounds the number of probes that can match it.
        let deficit: usize = counts
            .iter()
            .zip(hist)
            .map(|(p, s)| p.saturating_sub(*s))
            .sum();
        if deficit >= limit {
            return Ok(vec![]);
        }
    }
    if probes == 0 {
        return Ok(all(g, guaranteed));
    }
    let (dominant, &frequency) = counts.iter().enumerate().max_by_key(|(_, n)| *n).unwrap();
    let dominant = C::from_code(dominant as u32);
    let mut plan = Plan {
        grid: g,
        data,
        offsets,
        targets,
        guaranteed,
        limit: limit.min(probes + 1) as u32,
        candidates: None,
    };
    if data.len() - PAD < g.s.volume() {
        return Ok(plan.truncated(eq));
    }
    if t.box_sum
        && probes == frequency
        && probes == g.p.volume()
        && (64..=u32::MAX as usize).contains(&probes)
    {
        return Ok(boxsum::uniform(&plan, dominant, eq));
    }
    if frequency != probes && t.order != Order::Spatial {
        plan.order(&counts, hist, t.order);
    }
    plan.candidates = match t.filter {
        Filter::Anchor if !eq && limit == 1 => Some(plan.vote(1, hist.len())),
        Filter::Voting if !eq && (2..=probes).contains(&limit) => {
            Some(plan.vote(probes.min(limit + 7), hist.len()))
        }
        Filter::Dominant if frequency >= limit && g.p.volume() <= u32::MAX as usize => {
            Some(boxsum::filter(&plan, dominant, frequency, eq))
        }
        _ => None,
    };
    if let Some(opencl) = scan.opencl {
        if let Some(matches) = opencl.scan(&plan, eq)? {
            return Ok(matches);
        }
    }
    Ok(if eq {
        C::run::<true>(&plan, t)
    } else {
        C::run::<false>(&plan, t)
    })
}

pub(super) fn all(g: &Grid, count: i32) -> Vec<Match> {
    let mut out = Vec::with_capacity(g.origins.volume());
    for (y, z, _) in g.rows() {
        for x in 0..g.origins.w {
            g.emit(&mut out, x, y, z, count);
        }
    }
    out
}

impl<C: Code> Plan<'_, C> {
    fn order(&mut self, counts: &[usize], hist: &[usize], order: Order) {
        let mut keys: Vec<_> = (0..counts.len()).filter(|&k| counts[k] != 0).collect();
        keys.sort_unstable_by_key(|&k| (hist[k], k));
        // Counting sort by frequency, stable in spatial order even for
        // distinct keys with identical frequencies.
        let mut starts = vec![0; hist.len()];
        let mut pos = 0;
        let mut bucket = 0;
        for (i, &key) in keys.iter().enumerate() {
            if i == 0 || hist[key] != hist[keys[i - 1]] {
                bucket = pos
            }
            starts[key] = bucket;
            pos += counts[key];
        }
        let mut next: Vec<_> = (0..pos).collect();
        let mut indices = vec![0; pos];
        for (i, &c) in self.targets.iter().enumerate() {
            let slot = &mut next[starts[c.index()]];
            indices[*slot] = i;
            *slot += 1;
        }
        if let Order::Hybrid(k) = order {
            indices[k.min(pos)..].sort_unstable()
        }
        self.offsets = indices.iter().map(|&i| self.offsets[i]).collect();
        self.targets = indices.iter().map(|&i| self.targets[i]).collect();
    }

    // A survivor must match at least m-limit+1 of any m probes. Index
    // only the selected keys and scatter votes to possible origin offsets.
    fn vote(&self, m: usize, keys: usize) -> Vec<bool> {
        let mut index = vec![None; keys];
        for &c in &self.targets[..m] {
            index[c.index()] = Some(Vec::new())
        }
        let volume = self.grid.s.volume();
        for (i, &c) in self.data[..volume].iter().enumerate() {
            if let Some(list) = &mut index[c.index()] {
                list.push(i)
            }
        }
        let mut hits = vec![0usize; volume];
        for (&o, &c) in self.offsets[..m].iter().zip(&self.targets) {
            for &i in index[c.index()].as_ref().unwrap() {
                if i >= o {
                    hits[i - o] += 1
                }
            }
        }
        hits.into_iter()
            .map(|n| n > m - self.limit as usize)
            .collect()
    }

    fn truncated(&self, eq: bool) -> Vec<Match> {
        let mut out = Vec::new();
        for (y, z, base) in self.grid.rows() {
            for x in 0..self.grid.origins.w {
                let mut count = self.guaranteed;
                for (&o, &c) in self.offsets.iter().zip(&self.targets) {
                    let voxel = self.data.get(base + x + o).copied().unwrap_or_default();
                    if (voxel == c) == eq {
                        count += 1;
                    }
                    if count >= self.grid.skip {
                        break;
                    }
                }
                if count < self.grid.skip {
                    self.grid.emit(&mut out, x, y, z, count)
                }
            }
        }
        out
    }
}
