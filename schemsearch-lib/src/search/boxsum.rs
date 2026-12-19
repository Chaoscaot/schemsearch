use super::{kernel::Code, plan::Plan};
use crate::Match;

// In-place, separable box sums. At each step the outgoing element is
// read before being overwritten. The caller bounds the volume by u32::MAX.
fn windows<C: Code>(p: &Plan<C>, target: C, eq: bool) -> Vec<u32> {
    let g = p.grid;
    let mut sums: Vec<_> = p.data[..g.s.volume()]
        .iter()
        .map(|&v| u32::from((v == target) == eq))
        .collect();
    for row in sums.chunks_exact_mut(g.s.w) {
        let mut sum = row[..g.p.w].iter().sum::<u32>();
        for x in 0..g.origins.w - 1 {
            let next = sum - row[x] + row[x + g.p.w];
            row[x] = sum;
            sum = next;
        }
        row[g.origins.w - 1] = sum;
    }
    for plane in sums.chunks_exact_mut(g.s.w * g.s.l) {
        slide(plane, g.s.w, g.p.l);
    }
    slide(&mut sums, g.s.w * g.s.l, g.p.h);
    sums
}

fn slide(data: &mut [u32], stride: usize, width: usize) {
    if width == 1 {
        return;
    }
    let mut sum = vec![0u32; stride];
    for row in data[..stride * width].chunks_exact(stride) {
        for (s, &v) in sum.iter_mut().zip(row) {
            *s += v
        }
    }
    let tail = data.len() - stride * width;
    for i in (0..tail).step_by(stride) {
        let (before, after) = data[i..].split_at_mut(stride * width);
        for j in 0..stride {
            let old = sum[j];
            sum[j] = old - before[j] + after[j];
            before[j] = old;
        }
    }
    data[tail..tail + stride].copy_from_slice(&sum);
}

pub(super) fn uniform<C: Code>(p: &Plan<C>, target: C, eq: bool) -> Vec<Match> {
    let mut out = Vec::new();
    let sums = windows(p, target, eq);
    for (y, z, base) in p.grid.rows() {
        for (x, &n) in sums[base..base + p.grid.origins.w].iter().enumerate() {
            if n < p.limit {
                p.grid.emit(&mut out, x, y, z, p.guaranteed + n as i32)
            }
        }
    }
    out
}

pub(super) fn filter<C: Code>(p: &Plan<C>, target: C, frequency: usize, eq: bool) -> Vec<bool> {
    // At most volume-frequency mismatches can lie outside these probes.
    let other = p.grid.p.volume() - frequency;
    windows(p, target, eq)
        .into_iter()
        .map(|v| (v as usize).saturating_sub(other) < p.limit as usize)
        .collect()
}
