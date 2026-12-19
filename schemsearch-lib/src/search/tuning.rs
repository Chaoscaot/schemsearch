//! Internal controls for the differential tests and the standalone benchmark.
pub use super::reference::search_reference;
use super::{prepare, Grid, OpenClSearcher, Shape};
use crate::{Match, SearchBehavior};
use schemsearch_files::SpongeSchematic;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Scalar,
    Portable,
    Avx512,
    Auto,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Spatial,
    Rare,
    Hybrid(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    None,
    Anchor,
    Voting,
    Dominant,
}

#[derive(Clone, Copy, Debug)]
pub struct Tuning {
    pub parallel: bool,
    pub backend: Backend,
    pub bounds: bool,
    pub order: Order,
    pub check: usize,
    pub box_sum: bool,
    pub filter: Filter,
}
impl Default for Tuning {
    fn default() -> Self {
        Self {
            parallel: true,
            backend: Backend::Auto,
            bounds: true,
            order: Order::Rare,
            check: 4,
            box_sum: true,
            filter: Filter::None,
        }
    }
}

pub fn search_tuned(
    s: &SpongeSchematic,
    p: &SpongeSchematic,
    b: SearchBehavior,
    t: &Tuning,
) -> Vec<Match> {
    run(s, p, b, t, None, || {}).expect("CPU search is infallible")
}

pub fn profile(
    s: &SpongeSchematic,
    p: &SpongeSchematic,
    b: SearchBehavior,
    t: &Tuning,
) -> (Vec<Match>, Duration, Duration) {
    let start = Instant::now();
    let mut compact = None;
    let out = run(s, p, b, t, None, || compact = Some(start.elapsed()))
        .expect("CPU search is infallible");
    let total = start.elapsed();
    let compact = compact.unwrap_or(total);
    (out, compact, total - compact)
}

pub(super) struct Scan<'a> {
    pub tuning: &'a Tuning,
    pub opencl: Option<&'a OpenClSearcher>,
}

pub(super) fn run(
    s: &SpongeSchematic,
    p: &SpongeSchematic,
    b: SearchBehavior,
    t: &Tuning,
    opencl: Option<&OpenClSearcher>,
    prepared: impl FnOnce(),
) -> Result<Vec<Match>, String> {
    if s.width < p.width
        || s.height < p.height
        || s.length < p.length
        || p.palette.len() > s.palette.len()
    {
        return Ok(vec![]);
    }
    let blocks = p.block_data.len() as f32;
    let skip = math::round::ceil((blocks * (1.0 - b.threshold)) as f64, 0) as i32;
    let grid = Grid {
        s: s.into(),
        p: p.into(),
        origins: Shape {
            w: usize::from(s.width - p.width) + 1,
            h: usize::from(s.height - p.height) + 1,
            l: usize::from(s.length - p.length) + 1,
        },
        blocks,
        skip,
    };
    prepare::search(s, p, b, &grid, Scan { tuning: t, opencl }, prepared)
}

pub fn variants() -> Vec<(&'static str, Tuning)> {
    let v6 = Tuning::default();
    let v3 = Tuning {
        backend: Backend::Scalar,
        box_sum: false,
        ..v6
    };
    let v2 = Tuning {
        order: Order::Spatial,
        ..v3
    };
    vec![
        (
            "V1",
            Tuning {
                bounds: false,
                ..v2
            },
        ),
        ("V2", v2),
        ("V3", v3),
        (
            "V4",
            Tuning {
                backend: Backend::Portable,
                ..v3
            },
        ),
        (
            "V5",
            Tuning {
                backend: Backend::Auto,
                ..v2
            },
        ),
        ("V6", v6),
        (
            "V6/serial",
            Tuning {
                parallel: false,
                ..v6
            },
        ),
        ("V7/c1", Tuning { check: 1, ..v6 }),
        ("V7/c2", Tuning { check: 2, ..v6 }),
        ("V7/c8", Tuning { check: 8, ..v6 }),
        (
            "V7/k16",
            Tuning {
                order: Order::Hybrid(16),
                ..v6
            },
        ),
        (
            "V7/k64",
            Tuning {
                order: Order::Hybrid(64),
                ..v6
            },
        ),
        (
            "V8/off",
            Tuning {
                box_sum: false,
                ..v6
            },
        ),
        (
            "V8/on",
            Tuning {
                box_sum: true,
                ..v6
            },
        ),
        (
            "V9/anchor",
            Tuning {
                filter: Filter::Anchor,
                ..v6
            },
        ),
        (
            "V9/vote",
            Tuning {
                filter: Filter::Voting,
                ..v6
            },
        ),
        (
            "V9/window",
            Tuning {
                filter: Filter::Dominant,
                ..v6
            },
        ),
    ]
}
