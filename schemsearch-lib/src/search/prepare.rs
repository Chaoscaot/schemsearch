use super::{kernel::Code, plan, tuning::Scan, Grid};
use crate::{normalize_data, pattern_mapper::create_reverse_palette, Match, SearchBehavior};
use schemsearch_files::SpongeSchematic;
use std::collections::HashMap;

// All compact buffers have room for a full unaligned AVX-512 tail load.
pub(super) const PAD: usize = 64;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Key<'a> {
    Raw(i32),
    Name(&'a str),
}

pub(super) fn search(
    s: &SpongeSchematic,
    p: &SpongeSchematic,
    b: SearchBehavior,
    g: &Grid,
    scan: Scan<'_>,
    prepared: impl FnOnce(),
) -> Result<Vec<Match>, String> {
    let key = |name| {
        if b.ignore_block_data {
            Key::Name(normalize_data(name, true))
        } else {
            Key::Raw(s.palette.get(name).copied().unwrap_or(-1))
        }
    };
    // 0 is reserved for schematic-only values. Intern even holes in the
    // reverse palette: the mapper gives those the empty name.
    let mut keys = HashMap::new();
    let mut intern = |name| {
        let next = keys.len() as u32 + 1;
        *keys.entry(key(name)).or_insert(next)
    };
    let ids: Vec<_> = create_reverse_palette(p)
        .into_iter()
        .map(&mut intern)
        .collect();
    let mut air = if b.ignore_air || b.air_as_any {
        intern("minecraft:air")
    } else {
        0
    };
    let mut pattern: Vec<_> = p.block_data.iter().map(|&id| ids[id as usize]).collect();
    let never = keys.len() + 1;
    let mut sparse = HashMap::new();
    let dense = if b.ignore_block_data {
        create_reverse_palette(s)
            .into_iter()
            .map(|name| keys.get(&key(name)).copied().unwrap_or(0))
            .collect()
    } else {
        // Include common schematic-only IDs in the dense table, even
        // when the pattern contains just a single low-numbered key.
        let mut lut = vec![0; s.palette.len().min(65536)];
        for (key, code) in keys {
            let Key::Raw(id) = key else { unreachable!() };
            if (0..65536).contains(&id) {
                let id = id as usize;
                if lut.len() <= id {
                    lut.resize(id + 1, 0)
                }
                lut[id] = code;
            } else {
                sparse.insert(id, code);
            }
        }
        lut
    };
    // With both flags set the only compared pairs are air/air. Avoid
    // touching the schematic voxels unless stripping requires validation.
    if g.skip <= 0 || (b.ignore_air && b.air_as_any) {
        if b.ignore_block_data {
            for &id in &s.block_data {
                let _ = dense[id as usize];
            }
        }
        prepared();
        return Ok(if g.skip <= 0 {
            Vec::new()
        } else {
            plan::all(g, 0)
        });
    }
    let Some(volume) = g.s.w.checked_mul(g.s.l).and_then(|v| v.checked_mul(g.s.h)) else {
        return Ok(vec![]);
    };
    let lookup = |id: i32| {
        if b.ignore_block_data {
            dense[id as usize] // Validate the entire input, even the tail.
        } else {
            dense
                .get(id as usize)
                .copied()
                .unwrap_or_else(|| sparse.get(&id).copied().unwrap_or(0))
        }
    };

    let encode_bytes = || {
        encode_dense(&s.block_data, volume, never, &dense)
            .or_else(|| encode::<u8>(&s.block_data, volume, never, lookup))
    };
    macro_rules! compact {
        ($encoded:expr) => {{
            let Some((codes, hist)) = $encoded else {
                return Ok(vec![]);
            };
            if b.ignore_block_data {
                // Stripping creates classes only for values present in the
                // data. Missing classes (including absent air) all map to -1.
                for code in pattern.iter_mut().chain(std::iter::once(&mut air)) {
                    if hist[*code as usize] == 0 {
                        *code = never as u32
                    }
                }
            }
            prepared();
            plan::execute(g, &codes, &hist, &pattern, air, b, scan)
        }};
    }
    match never {
        0..=255 => compact!(encode_bytes()),
        256..=65535 => compact!(encode::<u16>(&s.block_data, volume, never, lookup)),
        _ => compact!(encode::<u32>(&s.block_data, volume, never, lookup)),
    }
}

// The common case fits in bytes. Eight separate histograms break the
// dependency chain on long air runs. A missed lookup retries the generic
// path, including its validation of stripped IDs and trailing voxels.
fn encode_dense(
    data: &[i32],
    volume: usize,
    never: usize,
    dense: &[u32],
) -> Option<(Vec<u8>, Vec<usize>)> {
    if data.len() != volume || volume > u32::MAX as usize || volume < 1024 {
        return None;
    }
    debug_assert!(never <= u8::MAX as usize);
    let lut: Vec<u8> = dense.iter().map(|&code| code as u8).collect();
    let mut counts = [[0u32; 256]; 8];
    let mut codes = Vec::new();
    codes.try_reserve_exact(volume.checked_add(PAD)?).ok()?;
    let (chunks, tail) = data.as_chunks::<8>();
    for chunk in chunks {
        let mut block = [0; 8];
        for i in 0..8 {
            let code = *lut.get(chunk[i] as usize)?;
            counts[i][code as usize] += 1;
            block[i] = code;
        }
        codes.extend_from_slice(&block);
    }
    for &id in tail {
        let code = *lut.get(id as usize)?;
        counts[0][code as usize] += 1;
        codes.push(code);
    }
    codes.resize(volume + PAD, 0);
    let mut hist = vec![0; never + 1];
    for row in &counts {
        for (sum, &count) in hist.iter_mut().zip(row) {
            *sum += count as usize;
        }
    }
    Some((codes, hist))
}

fn encode<C: Code>(
    data: &[i32],
    volume: usize,
    never: usize,
    lookup: impl Fn(i32) -> u32,
) -> Option<(Vec<C>, Vec<usize>)> {
    // Keep four independent counters on long runs of the same block.
    let mut counts = vec![[0usize; 4]; never + 1];
    let len = volume.min(data.len());
    let mut codes = Vec::new();
    codes.try_reserve_exact(len.checked_add(PAD)?).ok()?;
    codes.extend(data[..len].iter().enumerate().map(|(i, &id)| {
        let code = lookup(id);
        counts[code as usize][i % 4] += 1;
        C::from_code(code)
    }));
    for &id in &data[len..] {
        counts[lookup(id) as usize][0] += 1
    }
    // A truncated input uses a checked scalar loop for the missing part.
    codes.resize(len + PAD, C::default());
    Some((codes, counts.into_iter().map(|v| v.iter().sum()).collect()))
}
