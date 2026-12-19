use super::{
    kernel::Code,
    nbt_key::{index_block_entity_refs, BlockEntityKey},
    plan,
    tuning::Scan,
    Grid, Hit,
};
use crate::{normalize_data, pattern_mapper::create_reverse_palette, SearchBehavior};
use schemsearch_files::{BlockEntity, SpongeSchematic};
use std::collections::{HashMap, HashSet};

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
) -> Result<Vec<Hit>, String> {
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
    let block_keys_len = keys.len() as u32;

    let (s_be_refs, p_be_refs) = if !b.ignore_block_entities
        && (!s.block_entities.is_empty() || !p.block_entities.is_empty())
    {
        (index_block_entity_refs(s), index_block_entity_refs(p))
    } else {
        (HashMap::new(), HashMap::new())
    };
    let check_be = !s_be_refs.is_empty() || !p_be_refs.is_empty();
    let mut p_bes: HashMap<usize, BlockEntityKey> = HashMap::new();
    let mut be_keys: HashMap<(u32, BlockEntityKey), u32> = HashMap::new();
    let mut p_be_candidates: HashSet<(u32, &str)> = HashSet::new();
    let mut p_be_orig: Vec<(usize, u32)> = Vec::new();
    if check_be {
        p_bes.reserve(p_be_refs.len());
        p_be_orig.reserve(p_be_refs.len());
        for (&idx, &be) in &p_be_refs {
            let orig = pattern[idx];
            p_be_orig.push((idx, orig));
            p_be_candidates.insert((orig, be.id.as_str()));
            let be_key = BlockEntityKey::from_block_entity(be);
            let next = block_keys_len + be_keys.len() as u32 + 1;
            let code = *be_keys.entry((orig, be_key.clone())).or_insert(next);
            p_bes.insert(idx, be_key);
            pattern[idx] = code;
        }
    }
    let never = keys.len() + be_keys.len() + 1;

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

    // With both flags set and no block entities on air voxels, the only
    // compared pairs are air/air. Avoid touching the schematic voxels
    // unless stripping requires validation.
    let can_skip_both_air = b.ignore_air
        && b.air_as_any
        && (!check_be
            || (!p_be_orig.iter().any(|&(_, orig)| orig == air)
                && !s_be_refs.keys().any(|&idx| lookup(s.block_data[idx]) == air)));
    if g.skip <= 0 || can_skip_both_air {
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

    let encode_bytes = || {
        encode_dense(&s.block_data, volume, never, &dense)
            .or_else(|| encode::<u8>(&s.block_data, volume, never, lookup))
    };
    macro_rules! compact {
        ($encoded:expr) => {{
            let Some((mut codes, mut hist)) = $encoded else {
                return Ok(vec![]);
            };
            if check_be && (b.ignore_air || b.air_as_any) {
                let air_absent = b.ignore_block_data && hist[air as usize] == 0;
                let s_air_be = s_be_refs.keys().any(|&idx| codes[idx].index() as u32 == air);
                let p_air_be = p_be_orig
                    .iter()
                    .any(|&(_, orig)| orig == air || (air_absent && hist[orig as usize] == 0));
                if s_air_be || p_air_be {
                    // Restore block-only codes for the pattern so air checks stay decoupled
                    // from block entity equality on synthetic air-with-BE schematics.
                    for &(idx, orig) in &p_be_orig {
                        pattern[idx] = orig;
                    }
                    if b.ignore_block_data {
                        for code in pattern.iter_mut().chain(std::iter::once(&mut air)) {
                            if hist[*code as usize] == 0 {
                                *code = never as u32;
                            }
                        }
                    }
                    prepared();
                    return Ok(scalar_with_air_be(
                        g, &codes, &pattern, air, &s_be_refs, &p_bes, b,
                    ));
                }
            }
            if b.ignore_block_data {
                // Stripping creates classes only for values present in the
                // data. Missing classes (including absent air) all map to -1.
                let air_missing = hist[air as usize] == 0;
                for code in &mut pattern {
                    if *code <= block_keys_len && hist[*code as usize] == 0 {
                        *code = never as u32;
                    }
                }
                if air_missing {
                    air = never as u32;
                }
            }
            if check_be {
                for (idx, be) in s_be_refs {
                    let old_code = codes[idx].index() as u32;
                    // Only canonicalize full NBT when both the block code and BE id appear in the pattern.
                    let new_code = if old_code != 0
                        && p_be_candidates.contains(&(old_code, be.id.as_str()))
                    {
                        be_keys
                            .get(&(old_code, BlockEntityKey::from_block_entity(be)))
                            .copied()
                            .unwrap_or(0)
                    } else {
                        0
                    };
                    if new_code != old_code {
                        hist[old_code as usize] -= 1;
                        codes[idx] = Code::from_code(new_code);
                        hist[new_code as usize] += 1;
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

/// Slow scalar fallback only reached on synthetic schematics that attach a block entity
/// directly to `minecraft:air` (or a missing block when `air` is absent under `-d`)
/// while `--ignore-air` or `--air-as-any` is active.
fn scalar_with_air_be<C: Code>(
    g: &Grid,
    codes: &[C],
    pattern: &[u32],
    air: u32,
    s_be_refs: &HashMap<usize, &BlockEntity>,
    p_bes: &HashMap<usize, BlockEntityKey>,
    b: SearchBehavior,
) -> Vec<Hit> {
    let s_bes: HashMap<usize, BlockEntityKey> = s_be_refs
        .iter()
        .map(|(&idx, &be)| (idx, BlockEntityKey::from_block_entity(be)))
        .collect();
    let mut out = Vec::new();
    let n = pattern.len().min(g.p.volume());
    let data_len = codes.len().saturating_sub(PAD);
    for (y, z, base) in g.rows() {
        for x in 0..g.origins.w {
            let mut count = 0;
            for (p_idx, &p_code) in pattern[..n].iter().enumerate() {
                let row = p_idx / g.p.w;
                let s_idx = base + x + g.s.index(p_idx % g.p.w, row / g.p.l, row % g.p.l);
                let s_code = if s_idx < data_len {
                    codes[s_idx].index() as u32
                } else {
                    0
                };
                if (b.ignore_air && s_code != air) || (b.air_as_any && p_code != air) {
                    continue;
                }
                if s_code != p_code || s_bes.get(&s_idx) != p_bes.get(&p_idx) {
                    count += 1;
                    if count >= g.skip {
                        break;
                    }
                }
            }
            if count < g.skip {
                g.emit(&mut out, x, y, z, count);
            }
        }
    }
    out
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
