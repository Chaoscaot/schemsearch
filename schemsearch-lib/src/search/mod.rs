mod boxsum;
mod entities;
mod kernel;
#[cfg(target_arch = "x86_64")]
mod kernel_avx2;
#[cfg(target_arch = "x86_64")]
mod kernel_avx512;
mod nbt_key;
mod opencl;
mod plan;
mod prepare;
mod reference;
#[cfg(test)]
mod tests;
#[doc(hidden)]
pub mod tuning;

pub use opencl::OpenClSearcher;

use crate::{Match, SearchBehavior};
use schemsearch_files::SpongeSchematic;
use tuning::{search_tuned, Tuning};

pub fn search(
    schem: SpongeSchematic,
    pattern_schem: &SpongeSchematic,
    search_behavior: SearchBehavior,
) -> Vec<Match> {
    search_ref(&schem, pattern_schem, search_behavior)
}

/// Like [search], but borrows the schematic so callers can search it again.
pub fn search_ref(
    schem: &SpongeSchematic,
    pattern_schem: &SpongeSchematic,
    search_behavior: SearchBehavior,
) -> Vec<Match> {
    search_tuned(schem, pattern_schem, search_behavior, &Tuning::default())
}

#[derive(Clone, Copy)]
struct Shape {
    w: usize,
    h: usize,
    l: usize,
}

impl From<&SpongeSchematic> for Shape {
    fn from(s: &SpongeSchematic) -> Self {
        Self {
            w: s.width.into(),
            h: s.height.into(),
            l: s.length.into(),
        }
    }
}
impl Shape {
    fn volume(self) -> usize {
        self.w * self.l * self.h
    }
    fn index(self, x: usize, y: usize, z: usize) -> usize {
        x + self.w * (z + y * self.l)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Hit {
    pub x: u16,
    pub y: u16,
    pub z: u16,
    pub mismatches: i32,
}

struct Grid {
    s: Shape,
    p: Shape,
    origins: Shape,
    blocks: f32,
    skip: i32,
}
impl Grid {
    fn rows(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        (0..self.origins.h)
            .flat_map(move |y| (0..self.origins.l).map(move |z| (y, z, self.s.index(0, y, z))))
    }
    #[inline]
    fn emit(&self, out: &mut Vec<Hit>, x: usize, y: usize, z: usize, count: i32) {
        out.push(Hit {
            x: x as u16,
            y: y as u16,
            z: z as u16,
            mismatches: count,
        });
    }
    fn into_matches(&self, hits: Vec<Hit>) -> Vec<Match> {
        let blocks_i = self.blocks as i32;
        hits.into_iter()
            .map(|h| Match {
                x: h.x,
                y: h.y,
                z: h.z,
                percent: (blocks_i - h.mismatches) as f32 / self.blocks,
            })
            .collect()
    }
}
