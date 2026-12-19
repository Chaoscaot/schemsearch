use super::{kernel::drive, plan::Plan, tuning::Tuning};
use crate::Match;
use std::arch::x86_64::*;

macro_rules! kernel {
    ($name:ident,$ty:ty,$n:literal,$set:ident,$cmp:ident,$sub:ident) => {
        #[target_feature(enable = "avx2")]
        pub(super) unsafe fn $name<const EQ: bool>(
            p: &Plan<$ty>,
            t: &Tuning,
            rows: std::ops::Range<usize>,
        ) -> Vec<Match> {
            let check = t.check.max(1);
            let ones = $set(1);
            drive(p, rows, |base, offsets, targets, rem: &mut [$ty; $n]| {
                // SAFETY: rem is exactly 32 bytes, with no alignment requirement.
                let mut v = unsafe { _mm256_loadu_si256(rem.as_ptr().cast()) };
                let update = |v, o: usize, c: $ty| {
                    let i = base + o;
                    // SAFETY: base is a valid origin, o is inside the
                    // pattern, and encode appends at least 32 extra elements.
                    debug_assert!(i + $n <= p.data.len());
                    let data = unsafe { _mm256_loadu_si256(p.data.as_ptr().add(i).cast()) };
                    let equal = $cmp(data, $set(c as _));
                    let dec = if EQ {
                        _mm256_and_si256(equal, ones)
                    } else {
                        _mm256_andnot_si256(equal, ones)
                    };
                    $sub(v, dec)
                };
                // Fixed chunks let LLVM unroll the independent loads.
                macro_rules! chunks {
                    ($size:literal) => {{
                        let (os, tail_o) = offsets.as_chunks::<$size>();
                        let (cs, tail_c) = targets.as_chunks::<$size>();
                        for (o, c) in os.iter().zip(cs) {
                            for i in 0..$size {
                                v = update(v, o[i], c[i]);
                            }
                            if _mm256_testz_si256(v, v) != 0 {
                                return 0;
                            }
                        }
                        for (&o, &c) in tail_o.iter().zip(tail_c) {
                            v = update(v, o, c);
                        }
                    }};
                }
                match check {
                    1 => chunks!(1),
                    2 => chunks!(2),
                    8 => chunks!(8),
                    _ => chunks!(4),
                }
                // SAFETY: same 32-byte array as the load above.
                unsafe { _mm256_storeu_si256(rem.as_mut_ptr().cast(), v) };
                let live = !_mm256_movemask_epi8($cmp(v, _mm256_setzero_si256())) as u32;
                if $n == 32 {
                    u64::from(live)
                } else {
                    // movemask produces two bits per word. Compress to one.
                    let mut m = live & 0x55555555;
                    m = (m | (m >> 1)) & 0x33333333;
                    m = (m | (m >> 2)) & 0x0f0f0f0f;
                    m = (m | (m >> 4)) & 0x00ff00ff;
                    u64::from((m | (m >> 8)) & 0xffff)
                }
            })
        }
    };
}
kernel!(
    bytes,
    u8,
    32,
    _mm256_set1_epi8,
    _mm256_cmpeq_epi8,
    _mm256_subs_epu8
);
kernel!(
    words,
    u16,
    16,
    _mm256_set1_epi16,
    _mm256_cmpeq_epi16,
    _mm256_subs_epu16
);
