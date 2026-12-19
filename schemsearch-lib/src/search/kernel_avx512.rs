use super::{kernel::drive, plan::Plan, tuning::Tuning};
use crate::Match;
use std::arch::x86_64::*;

macro_rules! kernel {
    ($name:ident,$ty:ty,$n:literal,$set:ident,$eq:ident,$ne:ident,$sub:ident) => {
        #[target_feature(enable = "avx512f,avx512bw")]
        pub(super) unsafe fn $name<const EQ: bool>(
            p: &Plan<$ty>,
            t: &Tuning,
            rows: std::ops::Range<usize>,
        ) -> Vec<Match> {
            let check = t.check.max(1);
            let ones = $set(1);
            let zero = _mm512_setzero_si512();
            drive(p, rows, |base, offsets, targets, rem: &mut [$ty; $n]| {
                // SAFETY: rem is exactly 64 bytes, with no alignment requirement.
                let mut v = unsafe { _mm512_loadu_si512(rem.as_ptr().cast()) };
                let update = |v, o: usize, c: $ty| {
                    let i = base + o;
                    // SAFETY: base is a valid origin, o is inside the
                    // pattern, and encode appends 64 extra elements.
                    debug_assert!(i + $n <= p.data.len());
                    let data = unsafe { _mm512_loadu_si512(p.data.as_ptr().add(i).cast()) };
                    let target = $set(c as _);
                    let mask = if EQ {
                        $eq(data, target)
                    } else {
                        $ne(data, target)
                    };
                    $sub(v, mask, v, ones)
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
                            if $ne(v, zero) == 0 {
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
                // SAFETY: same 64-byte array as the load above.
                unsafe { _mm512_storeu_si512(rem.as_mut_ptr().cast(), v) };
                $ne(v, zero) as u64
            })
        }
    };
}
kernel!(
    bytes,
    u8,
    64,
    _mm512_set1_epi8,
    _mm512_cmpeq_epi8_mask,
    _mm512_cmpneq_epi8_mask,
    _mm512_mask_subs_epu8
);
kernel!(
    words,
    u16,
    32,
    _mm512_set1_epi16,
    _mm512_cmpeq_epi16_mask,
    _mm512_cmpneq_epi16_mask,
    _mm512_mask_subs_epu16
);
