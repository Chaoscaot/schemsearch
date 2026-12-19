use super::{
    plan::Plan,
    tuning::{Backend, Tuning},
};
use crate::Match;
use rayon::prelude::*;
use std::ops::Range;

pub(super) trait Code: Sync + Copy + Default + Eq {
    const MAX: u32;
    fn from_code(n: u32) -> Self;
    fn index(self) -> usize;
    fn decrement(self, hit: bool) -> Self;
    fn run<const EQ: bool>(p: &Plan<Self>, t: &Tuning) -> Vec<Match>;
}
macro_rules! code {
    ($ty:ty, $lanes:literal $(, $avx:ident)?) => {
        impl Code for $ty {
            const MAX: u32 = <$ty>::MAX as u32;

            fn from_code(n: u32) -> Self {
                n as Self
            }

            fn index(self) -> usize {
                self as usize
            }

            fn decrement(self, hit: bool) -> Self {
                self.saturating_sub(hit as Self)
            }

            fn run<const EQ: bool>(p: &Plan<Self>, t: &Tuning) -> Vec<Match> {
                if t.backend == Backend::Scalar {
                    return scan(p, t, portable::<Self, 1, EQ>);
                }
                $(
                    #[cfg(target_arch = "x86_64")]
                    if matches!(t.backend, Backend::Auto | Backend::Avx512)
                        && is_x86_feature_detected!("avx512f")
                        && is_x86_feature_detected!("avx512bw")
                    {
                        // SAFETY: both features checked before dispatch.
                        return scan(p, t, |p, t, rows| unsafe {
                            super::kernel_avx512::$avx::<EQ>(p, t, rows)
                        });
                    }
                    #[cfg(target_arch = "x86_64")]
                    if t.backend == Backend::Auto && is_x86_feature_detected!("avx2") {
                        // SAFETY: feature checked once for the whole scan.
                        return scan(p, t, |p, t, rows| unsafe {
                            super::kernel_avx2::$avx::<EQ>(p, t, rows)
                        });
                    }
                )?
                scan(p, t, portable::<Self, $lanes, EQ>)
            }
        }
    };
}
code!(u8, 32, bytes);
code!(u16, 16, words);
code!(u32, 8);

// A few million probes barely amortize scheduling on the fixture scans.
// Keep small searches off Rayon entirely, including pool initialization.
const PARALLEL_WORK: usize = 12_000_000;

// Cap in-flight parallel batch origins so dense-match scans do not double peak memory.
const PARALLEL_BATCH_ORIGINS: usize = 524_288;

fn scan<C: Code>(
    p: &Plan<C>,
    t: &Tuning,
    kernel: impl Fn(&Plan<C>, &Tuning, Range<usize>) -> Vec<Match> + Sync,
) -> Vec<Match> {
    let origins = p.grid.origins;
    let rows = origins.h * origins.l;
    let work = origins.volume().saturating_mul(p.limit as usize);
    if !t.parallel || rows < 2 || work < PARALLEL_WORK {
        return kernel(p, t, 0..rows);
    }
    let threads = rayon::current_num_threads();
    if threads == 1 {
        return kernel(p, t, 0..rows);
    }

    // Indexed collection preserves row order even when other schematics
    // share the pool. Bound each batch so chunk vectors drop before peak growth.
    let batch_rows = (PARALLEL_BATCH_ORIGINS / origins.w.max(1))
        .max(1)
        .min(rows);
    let mut out = Vec::new();
    for batch_start in (0..rows).step_by(batch_rows) {
        let batch_end = (batch_start + batch_rows).min(rows);
        let chunk = (batch_end - batch_start).div_ceil(threads * 2);
        let parts: Vec<_> = (batch_start..batch_end)
            .into_par_iter()
            .step_by(chunk)
            .map(|start| kernel(p, t, start..(start + chunk).min(batch_end)))
            .collect();
        for part in parts {
            out.extend(part);
        }
    }
    out
}

// Run stages of at most MAX-1 probes. A wide counter clamped to MAX
// therefore cannot saturate. For a smaller counter saturation means the
// lane really is dead. Every surviving lane retains its exact count.
#[inline(always)]
pub(super) fn drive<C: Code, const N: usize>(
    p: &Plan<C>,
    rows: Range<usize>,
    mut stage: impl FnMut(usize, &[usize], &[C], &mut [C; N]) -> u64,
) -> Vec<Match> {
    let mut out = Vec::with_capacity(4);
    let g = p.grid;
    for index in rows {
        let (y, z) = (index / g.origins.l, index % g.origins.l);
        let row = g.s.index(0, y, z);
        for x in (0..g.origins.w).step_by(N) {
            let base = row + x;
            let valid = N.min(g.origins.w - x);
            let mut left = [0u32; N];
            left[..valid].fill(p.limit);
            if let Some(allowed) = &p.candidates {
                for (i, counter) in left[..valid].iter_mut().enumerate() {
                    if !allowed[base + i] {
                        *counter = 0
                    }
                }
                if left.iter().all(|&x| x == 0) {
                    continue;
                }
            }
            let mut start = 0usize;
            let mut mask;
            loop {
                let end = p
                    .offsets
                    .len()
                    .min(start.saturating_add((C::MAX - 1) as usize));
                let mut rem = left.map(|l| C::from_code(l.min(C::MAX)));
                mask = stage(
                    base,
                    &p.offsets[start..end],
                    &p.targets[start..end],
                    &mut rem,
                );
                if mask == 0 {
                    break;
                }
                for i in 0..N {
                    left[i] = left[i].saturating_sub(C::MAX) + rem[i].index() as u32;
                }
                if end == p.offsets.len() {
                    break;
                }
                start = end;
            }
            while mask != 0 {
                let lane = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                g.emit(
                    &mut out,
                    x + lane,
                    y,
                    z,
                    p.guaranteed + (p.limit - left[lane]) as i32,
                );
            }
        }
    }
    out
}

fn portable<C: Code, const N: usize, const EQ: bool>(
    p: &Plan<C>,
    t: &Tuning,
    rows: Range<usize>,
) -> Vec<Match> {
    let check = t.check.max(1);
    drive(p, rows, |base, offsets, targets, rem: &mut [C; N]| {
        for (os, cs) in offsets.chunks(check).zip(targets.chunks(check)) {
            for (&o, &c) in os.iter().zip(cs) {
                let voxels: &[C; N] = p.data[base + o..base + o + N].try_into().unwrap();
                for i in 0..N {
                    rem[i] = rem[i].decrement((voxels[i] == c) == EQ);
                }
            }
            if rem.iter().all(|&r| r.index() == 0) {
                return 0;
            }
        }
        let mut mask = 0;
        for (i, r) in rem.iter().enumerate() {
            mask |= u64::from(r.index() != 0) << i
        }
        mask
    })
}
