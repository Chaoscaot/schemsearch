use super::{kernel::Code, plan::Plan, tuning::*, *};
use nbt::CompoundTag;
use std::path::PathBuf;

pub(super) fn behavior(flags: u8, threshold: f32) -> SearchBehavior {
    SearchBehavior {
        ignore_block_data: flags & 1 != 0,
        ignore_air: flags & 2 != 0,
        air_as_any: flags & 4 != 0,
        ignore_entities: false,
        ignore_block_entities: false,
        invalid_nbt: false,
        threshold,
    }
}
pub(super) fn same(a: &[Match], b: &[Match]) {
    let bits = |m: &Match| (m.x, m.y, m.z, m.percent.to_bits());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        assert_eq!(bits(x), bits(y))
    }
}
fn backends() -> impl Iterator<Item = Backend> {
    let mut backends = vec![Backend::Auto, Backend::Portable];
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx512f") && is_x86_feature_detected!("avx512bw") {
        backends.push(Backend::Avx512);
    }
    backends.into_iter()
}

fn compare(s: &SpongeSchematic, p: &SpongeSchematic, b: SearchBehavior) {
    let expected = search_reference(s.clone(), p, b);
    for backend in backends() {
        let t = Tuning {
            backend,
            ..Tuning::default()
        };
        same(&expected, &search_tuned(s, p, b, &t));
    }
}

fn fixture(name: &str, thresholds: &[f32]) {
    let load = |name: &str| {
        SpongeSchematic::load(&PathBuf::from(format!("../tests/{name}.schem"))).unwrap()
    };
    let s = load(name);
    for pattern in [
        "gray_castle_complex",
        "iron_block",
        "endstone_large",
        "Pattern",
    ] {
        let p = load(pattern);
        for flags in 0..8 {
            for &t in thresholds {
                compare(&s, &p, behavior(flags, t));
            }
        }
    }
}

macro_rules! fixtures {
    ($($id:ident: $name:literal),+ $(,)?)=>{
        $(
        mod $id {
            #[test]
            fn ci(){super::fixture($name,&[0.5,0.9])}
            #[test]
            #[ignore="exhaustive differential matrix"]
            fn exhaustive(){super::fixture($name,&[-1.,0.,0.5,0.75,0.9,0.99,1.])}
        }
        )+
    }
}
fixtures! {
    random:"Random", simple:"simple",
    buttercreme:"warships/AaZ_Buttercreme", donauwelle:"warships/Donauwelle",
    greyfly:"warships/GreyFly-by-Bosslar", invincible:"warships/HMS-Invincible_by_aaZ",
    rotterdam:"warships/HRMS_Rotterdam", helgoland:"warships/SMS_Helgoland",
    oklahoma:"warships/USS_Oklahoma", fortress:"wargears/Blue_Fortress",
    dear_god:"wargears/Dear-God", castle:"wargears/GrayCastle",
    super_star:"wargears/PXSuperStarVI", predator:"wargears/Predator_X", owl:"wargears/WarpedOwl",
}

struct Rng(u64);
impl Rng {
    fn pick(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let x = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        let x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        (x ^ (x >> 31)) as usize % n
    }
}

pub(super) fn schematic(w: u16, h: u16, l: u16, keys: i32) -> SpongeSchematic {
    let names = [
        "x",
        "x[a=1]",
        "minecraft:air",
        "minecraft:air[v=1]",
        "minecraft:cave_air",
        "",
        "y",
    ];
    SpongeSchematic {
        width: w,
        height: h,
        length: l,
        palette_max: keys,
        palette: (0..keys)
            .map(|id| {
                (
                    names
                        .get(id as usize)
                        .map_or_else(|| id.to_string(), |&s| s.to_owned()),
                    id,
                )
            })
            .collect(),
        block_data: vec![0; w as usize * h as usize * l as usize],
        block_entities: vec![],
        offset: [0; 3],
        metadata: CompoundTag::new(),
        entities: None,
        data_version: 1,
    }
}

#[test]
fn seeded_differential() {
    let mut r = Rng(0x1234_5678);
    for case in 0..20_000 {
        let flags = r.pick(8) as u8;
        let w = 1 + r.pick(7) as u16;
        let h = 1 + r.pick(3) as u16;
        let l = 1 + r.pick(3) as u16;
        let extra = [0, 1, 30, 31, 32, 33, 63, 64, 65][r.pick(9)];
        let mut s = schematic(w + extra, h + r.pick(2) as u16, l + r.pick(2) as u16, 7);
        let mut p = schematic(w, h, l, 7);
        for id in &mut s.block_data {
            *id = r.pick(7) as i32
        }
        let shape = Shape::from(&s);
        let origin = r.pick(extra as usize + 1);
        for (i, id) in p.block_data.iter_mut().enumerate() {
            let row = i / w as usize;
            *id = if r.pick(5) == 0 {
                r.pick(7) as i32
            } else {
                s.block_data
                    [shape.index(origin + i % w as usize, row / l as usize, row % l as usize)]
            };
        }
        match case % 12 {
            0 => {
                p.palette.remove("minecraft:air");
            }
            1 => {
                p.palette.remove("x");
                s.palette.remove("minecraft:air");
            }
            2 => {
                for v in [&mut s, &mut p] {
                    v.palette.remove("minecraft:air");
                    v.palette.remove("minecraft:air[v=1]");
                }
            }
            3 => {
                s.palette.insert("x".into(), 1);
                p.palette.insert("y".into(), 2);
            }
            4 => {
                for id in &mut s.block_data {
                    if *id == 2 || *id == 3 {
                        *id = 0
                    }
                }
                if case % 24 == 4 {
                    s.block_data.push(2)
                }
            }
            5 => {
                s.palette.remove("x");
            }
            6 => {
                p.block_data.extend([0, 2, 6]);
                s.block_data.extend([1, 3]);
            }
            7 => {
                s.width = w - 1;
            }
            8 => match r.pick(3) {
                0 => p.width = 0,
                1 => p.height = 0,
                _ => p.length = 0,
            },
            9 if flags & 1 == 0 => {
                s.palette.insert("x".into(), -1);
                s.palette.insert("y".into(), i32::MAX);
                for id in &mut s.block_data {
                    *id = [-1, -77, 65536, i32::MAX, 0, 2, 6][*id as usize]
                }
            }
            10 => {
                p.block_data.fill(0);
                s.block_data.fill(0)
            }
            _ => {}
        }
        let n = p.block_data.len();
        let boundary = 1. - r.pick(n + 1) as f32 / n as f32;
        let threshold = [
            -0.5,
            0.,
            1.,
            1.5,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            boundary,
            boundary - f32::EPSILON,
            boundary + f32::EPSILON,
            0.5,
            0.9,
        ][r.pick(12)];
        compare(&s, &p, behavior(flags, threshold));
    }
}

#[test]
fn invalid_indices() {
    use std::panic::catch_unwind;
    let valid = schematic(2, 1, 1, 2);
    for i in 0..5 {
        let mut bad = valid.clone();
        match i {
            0 => bad.block_data[0] = -1,
            1 => bad.block_data.push(2),
            2 => bad.palette_max = -1,
            3 => *bad.palette.get_mut("x").unwrap() = -1,
            _ => *bad.palette.get_mut("x").unwrap() = 2,
        }
        for (s, p) in [(&bad, &valid), (&valid, &bad)] {
            for flags in 0..2 {
                let b = behavior(flags, 1.);
                let reference = catch_unwind(|| search_reference(s.clone(), p, b));
                let actual = catch_unwind(|| search(s.clone(), p, b));
                assert_eq!(reference.is_err(), actual.is_err());
            }
        }
        bad.width = 3;
        assert!(search(valid.clone(), &bad, behavior(1, 0.)).is_empty());
    }
}

#[test]
fn short_data() {
    let mut s = schematic(4, 1, 1, 2);
    let mut p = schematic(3, 1, 1, 2);
    s.block_data.truncate(2);
    p.block_data.truncate(2);
    let found = search(s.clone(), &p, behavior(0, -1.));
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].percent, 1.);
    assert_eq!(found[1].percent, 0.5);
    // The original exits on the first mismatch before reaching missing data.
    p.block_data.fill(1);
    assert!(search(s, &p, behavior(0, 0.9)).is_empty());
}

#[test]
fn wide_palettes_and_limits() {
    for keys in [2, 254, 255, 65534, 65535] {
        let mut s = schematic(260, 256, 1, keys);
        let mut p = schematic(256, 256, 1, keys);
        for (i, id) in s.block_data.iter_mut().enumerate() {
            *id = i as i32 % keys
        }
        for (i, id) in p.block_data.iter_mut().enumerate() {
            *id = (i as i32 + 1) % keys
        }
        compare(&s, &p, behavior(0, -0.5));
    }
}

fn kernel_cases<C: Code, const EQ: bool>() {
    let mut rng = Rng(11);
    for valid in 1..=64 {
        for len in [310, 70000] {
            let shape = Shape {
                w: len + valid - 1,
                h: 1,
                l: 1,
            };
            let g = Grid {
                s: shape,
                p: Shape { w: len, ..shape },
                origins: Shape { w: valid, ..shape },
                skip: 0,
                blocks: len as f32,
            };
            let data: Vec<_> = (0..shape.w + prepare::PAD)
                .map(|_| C::from_code(rng.pick(3) as u32))
                .collect();
            let targets: Vec<_> = (0..len).map(|_| C::from_code(rng.pick(3) as u32)).collect();
            let counts: Vec<_> = (0..valid)
                .map(|x| {
                    data[x..]
                        .iter()
                        .zip(&targets)
                        .filter(|(a, b)| (*a == *b) == EQ)
                        .count()
                })
                .collect();
            let limits = if len == 310 { 1..=300 } else { 65536..=65537 };
            let mut plan = Plan {
                grid: &g,
                data: &data,
                offsets: (0..len).collect(),
                targets,
                guaranteed: 0,
                limit: 0,
                candidates: None,
            };
            for limit in limits {
                plan.limit = limit;
                let mut expected = Vec::new();
                for (x, &n) in counts.iter().enumerate() {
                    if n < limit as usize {
                        g.emit(&mut expected, x, 0, 0, n as i32)
                    }
                }
                let expected = g.into_matches(expected);
                for backend in backends() {
                    same(
                        &expected,
                        &g.into_matches(C::run::<EQ>(
                            &plan,
                            &Tuning {
                                backend,
                                ..Tuning::default()
                            },
                        )),
                    )
                }
            }
        }
    }
}

#[test]
fn kernels() {
    kernel_cases::<u8, false>();
    kernel_cases::<u8, true>();
    kernel_cases::<u16, false>();
    kernel_cases::<u16, true>();
    kernel_cases::<u32, false>();
    kernel_cases::<u32, true>();
}

#[test]
fn tuning_invariance() {
    let mut rng = Rng(104);
    let mut s = schematic(39, 6, 6, 7);
    for id in &mut s.block_data {
        *id = rng.pick(3) as i32
    }
    let mut p = schematic(4, 4, 4, 7);
    for solid in [true, false] {
        if !solid {
            for (i, id) in p.block_data.iter_mut().enumerate() {
                *id = s.block_data[Shape::from(&s).index(i % 4, i / 16, i / 4 % 4)];
            }
        }
        for flags in 0..8 {
            for threshold in [-1., 0.5, 0.99] {
                let b = behavior(flags, threshold);
                let expected = search_reference(s.clone(), &p, b);
                for (_, t) in variants() {
                    same(&expected, &search_tuned(&s, &p, b, &t));
                }
            }
        }
    }
}

#[test]
fn parallel_tuning_invariance() {
    // Enough work to cross the row threshold. Many survivors span y/z
    // boundaries and the last partial vector.
    let mut s = schematic(109, 31, 31, 2);
    let mut p = schematic(8, 8, 8, 2);
    p.block_data[0] = 1;
    for id in s.block_data.iter_mut().step_by(7) {
        *id = 1;
    }
    let b = behavior(0, 0.5);
    let expected = search_reference(s.clone(), &p, b);
    rayon::ThreadPoolBuilder::new()
        .num_threads(3)
        .build()
        .unwrap()
        .install(|| {
            for parallel in [false, true] {
                same(
                    &expected,
                    &search_tuned(
                        &s,
                        &p,
                        b,
                        &Tuning {
                            parallel,
                            ..Tuning::default()
                        },
                    ),
                );
            }
        });
}

#[test]
fn dense_fallback() {
    for id in [-1, 55, 65536] {
        let mut s = schematic(1027, 1, 1, 2);
        let p = schematic(2, 1, 1, 2);
        *s.palette.get_mut("x").unwrap() = id;
        s.block_data[1026] = id;
        compare(&s, &p, behavior(0, 0.5));
    }
}

fn make_item(id: &str, slot: i8, count: i8) -> CompoundTag {
    let mut item = CompoundTag::new();
    item.insert_str("id", id);
    item.insert("Slot", slot);
    item.insert("Count", count);
    item
}

fn make_be(id: &str, pos: [i32; 3], data: CompoundTag) -> schemsearch_files::BlockEntity {
    schemsearch_files::BlockEntity {
        id: id.to_owned(),
        pos,
        data,
    }
}

fn make_entity(id: &str, pos: [f64; 3], data: CompoundTag) -> schemsearch_files::Entity {
    schemsearch_files::Entity {
        id: id.to_owned(),
        pos,
        data,
    }
}

fn behavior5(flags: u8, threshold: f32) -> SearchBehavior {
    SearchBehavior {
        ignore_block_data: flags & 1 != 0,
        ignore_air: flags & 2 != 0,
        air_as_any: flags & 4 != 0,
        ignore_block_entities: flags & 8 != 0,
        ignore_entities: flags & 16 != 0,
        invalid_nbt: false,
        threshold,
    }
}

#[test]
fn block_entity_data_search() {
    let mut s = schematic(4, 1, 1, 2);
    // Use block states with different properties to test interaction with ignore_block_data.
    s.palette.clear();
    s.palette.insert("minecraft:chest[facing=north]".into(), 0);
    s.palette.insert("minecraft:chest[facing=south]".into(), 1);
    s.palette_max = 2;
    s.block_data = vec![0, 0, 1, 0];

    let mut p = schematic(1, 1, 1, 2);
    p.palette = s.palette.clone();
    p.palette_max = 2;
    p.block_data = vec![0];

    // Pattern chest: TNT in slot 0, CustomName "cannon", keys in order (Items, CustomName).
    let mut p_data = CompoundTag::new();
    p_data.insert_compound_tag_vec("Items", [make_item("minecraft:tnt", 0, 64)]);
    p_data.insert_str("CustomName", "cannon");
    p.block_entities.push(make_be("minecraft:chest", [0, 0, 0], p_data));

    // x=0: exact match with reversed key order and leaked top-level x/y/z world coords.
    let mut d0 = CompoundTag::new();
    d0.insert_str("CustomName", "cannon");
    d0.insert("x", 100i32);
    d0.insert("y", 64i32);
    d0.insert("z", -200i32);
    d0.insert_compound_tag_vec("Items", [make_item("minecraft:tnt", 0, 64)]);
    // x=1: nested item id differs (stone instead of tnt) -> must NOT match!
    let mut d1 = CompoundTag::new();
    d1.insert_str("CustomName", "cannon");
    d1.insert_compound_tag_vec("Items", [make_item("minecraft:stone", 0, 64)]);
    // x=2: same BE data as pattern, but block facing=south -> matches only with ignore_block_data.
    let mut d2 = CompoundTag::new();
    d2.insert_str("CustomName", "cannon");
    d2.insert_compound_tag_vec("Items", [make_item("minecraft:tnt", 0, 64)]);
    // x=3: no block entity at all -> mismatches when checking BEs.
    s.block_entities = vec![
        make_be("minecraft:chest", [0, 0, 0], d0),
        make_be("minecraft:chest", [1, 0, 0], d1),
        make_be("minecraft:chest", [2, 0, 0], d2),
        // Out-of-bounds BE must be ignored safely.
        make_be("minecraft:chest", [-1, 0, 0], CompoundTag::new()),
        make_be("minecraft:chest", [99, 0, 0], CompoundTag::new()),
    ];

    // Exact block + BE search: only x=0 matches.
    let b = behavior5(0, 0.9);
    compare(&s, &p, b);
    let m = search(s.clone(), &p, b);
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].x, m[0].percent), (0, 1.0));

    // Ignore block state data, still check BE data: x=0 and x=2 match (x=1 wrong item, x=3 no BE).
    let b = behavior5(1, 0.9);
    compare(&s, &p, b);
    let m = search(s.clone(), &p, b);
    assert_eq!(m.iter().map(|m| m.x).collect::<Vec<_>>(), vec![0, 2]);

    // Ignore BE data, keep block state data: x=0, x=1, x=3 match (all facing=north).
    let b = behavior5(8, 0.9);
    compare(&s, &p, b);
    let m = search(s.clone(), &p, b);
    assert_eq!(m.iter().map(|m| m.x).collect::<Vec<_>>(), vec![0, 1, 3]);

    // Ignore both: all 4 positions match.
    let b = behavior5(9, 0.9);
    compare(&s, &p, b);
    assert_eq!(search(s.clone(), &p, b).len(), 4);

    // Pattern without BE vs schematic with BEs: only x=3 (no BE) matches when BE search is on.
    p.block_entities.clear();
    let b = behavior5(0, 0.9);
    compare(&s, &p, b);
    let m = search(s.clone(), &p, b);
    assert_eq!(m.iter().map(|m| m.x).collect::<Vec<_>>(), vec![3]);
}

#[test]
fn block_entity_fixture_greyfly_threshold() {
    let load = |name: &str| {
        SpongeSchematic::load(&PathBuf::from(format!("../tests/{name}.schem"))).unwrap()
    };
    let ship = load("warships/GreyFly-by-Bosslar");
    let castle = load("gray_castle_complex");
    // gray_castle_complex has 2 signs with GlowingText:0 missing from GreyFly (1073/1078 vs 1075/1078).
    let with_be = search(ship.clone(), &castle, behavior5(0, 0.9));
    let without_be = search(ship.clone(), &castle, behavior5(8, 0.9));
    assert_eq!(with_be.len(), 1);
    assert_eq!(without_be.len(), 1);
    assert_eq!(with_be[0].percent, 1073.0 / 1078.0);
    assert_eq!(without_be[0].percent, 1075.0 / 1078.0);

    // Threshold 0.996 separates the two modes cleanly.
    assert!(search(ship.clone(), &castle, behavior5(0, 0.996)).is_empty());
    assert_eq!(search(ship, &castle, behavior5(8, 0.996)).len(), 1);
}

#[test]
fn block_entity_wide_palette_and_air_fallback() {
    // > 255 distinct (block, BE) composite codes forces u8 -> u16 code width.
    let mut s = schematic(270, 1, 1, 2);
    let mut p = schematic(260, 1, 1, 2);
    for i in 0..260 {
        let mut d = CompoundTag::new();
        d.insert("n", i as i32);
        p.block_entities
            .push(make_be("minecraft:sign", [i, 0, 0], d.clone()));
        s.block_entities
            .push(make_be("minecraft:sign", [i + 5, 0, 0], d));
    }
    let m = search(s.clone(), &p, behavior5(0, 0.999));
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].x, 5);
    compare(&s, &p, behavior5(0, 0.999));

    // Synthetic BE attached to minecraft:air exercises air-flag fallback across all 16 BE/block combos.
    let mut s_air = schematic(4, 1, 1, 4);
    let mut p_air = schematic(2, 1, 1, 4);
    s_air.block_data = vec![2, 0, 2, 2]; // 2 = minecraft:air
    p_air.block_data = vec![2, 2];
    let mut d = CompoundTag::new();
    d.insert_str("tag", "a");
    s_air.block_entities.push(make_be("minecraft:sign", [2, 0, 0], d.clone()));
    p_air.block_entities.push(make_be("minecraft:sign", [0, 0, 0], d));
    for flags in 0..16 {
        for t in [-0.5, 0.0, 0.5, 0.9] {
            compare(&s_air, &p_air, behavior5(flags, t));
        }
    }
}

#[test]
fn entity_search_semantics() {
    let mut s = schematic(5, 1, 1, 2);
    let mut p = schematic(1, 1, 1, 2);

    // Pattern: 1 block + 1 armor_stand at (0.5, 0.0, 0.5) with CustomName "bot" and a random UUID.
    let mut p_data = CompoundTag::new();
    p_data.insert_str("CustomName", "bot");
    p_data.insert("NoGravity", 1i8);
    p_data.insert("UUID", ::nbt::Tag::IntArray(vec![1, 2, 3, 4]));
    p_data.insert("TileX", 10i32);
    p.entities = Some(vec![make_entity(
        "minecraft:armor_stand",
        [0.5, 0.0, 0.5],
        p_data,
    )]);

    // x=0: no entity.
    // x=1: matching armor_stand with different UUID, different TileX, reversed key order, and 1e-12 fp drift.
    let mut e1 = CompoundTag::new();
    e1.insert("NoGravity", 1i8);
    e1.insert_str("CustomName", "bot");
    e1.insert("UUID", ::nbt::Tag::IntArray(vec![9, 8, 7, 6]));
    e1.insert("TileX", 999i32);
    // x=2: armor_stand with different CustomName -> mismatch.
    let mut e2 = CompoundTag::new();
    e2.insert("NoGravity", 1i8);
    e2.insert_str("CustomName", "other");
    // x=3: wrong entity type (cow) -> mismatch.
    // x=4: matching armor_stand PLUS an extra cow in the same block -> 2/3 match.
    s.entities = Some(vec![
        make_entity("minecraft:armor_stand", [1.5 + 1e-12, 0.0, 0.5 - 1e-12], e1.clone()),
        make_entity("minecraft:armor_stand", [2.5, 0.0, 0.5], e2),
        make_entity("minecraft:cow", [3.5, 0.0, 0.5], CompoundTag::new()),
        make_entity("minecraft:armor_stand", [4.5, 0.0, 0.5], e1),
        make_entity("minecraft:cow", [4.5, 0.0, 0.5], CompoundTag::new()),
    ]);

    // Default (entities enabled): only x=1 matches at 0.9.
    let b = behavior5(0, 0.9);
    compare(&s, &p, b);
    let m = search(s.clone(), &p, b);
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].x, m[0].percent), (1, 1.0));

    // At threshold 0.6: x=1 (1.0) and x=4 (2/3 = 0.6667) match; x=0 (0.5), x=2 (1/3), x=3 (1/3) do not.
    let b = behavior5(0, 0.6);
    compare(&s, &p, b);
    let m = search(s.clone(), &p, b);
    assert_eq!(m.len(), 2);
    assert_eq!((m[0].x, m[0].percent), (1, 1.0));
    assert_eq!((m[1].x, m[1].percent), (4, 2.0 / 3.0));

    // With ignore_entities: all 5 origins match at 1.0.
    let b = behavior5(16, 0.9);
    compare(&s, &p, b);
    assert_eq!(search(s.clone(), &p, b).len(), 5);

    // Pattern with 0 entities vs schematic with entities: only x=0 matches at 0.9.
    p.entities = None;
    let b = behavior5(0, 0.9);
    compare(&s, &p, b);
    let m = search(s.clone(), &p, b);
    assert_eq!(m.iter().map(|m| m.x).collect::<Vec<_>>(), vec![0]);

    // An entity outside the candidate window must not flip a block-only 0.7f cutoff.
    let mut s_out = schematic(11, 1, 1, 2);
    let mut p_out = schematic(10, 1, 1, 2);
    for i in [0, 1, 2, 10] {
        s_out.block_data[i] = 1;
    }
    p_out.block_data.fill(0);
    // Both x=0 and x=1 have 7/10 match, rejected at threshold 0.7f (skip = ceil(10 * 0.3) = 3).
    assert!(search(s_out.clone(), &p_out, behavior5(0, 0.7)).is_empty());
    // Entity at x=10.5 lies outside x=0's window [0, 10).
    s_out.entities = Some(vec![make_entity(
        "minecraft:cow",
        [10.5, 0.0, 0.5],
        CompoundTag::new(),
    )]);
    assert!(search(s_out.clone(), &p_out, behavior5(0, 0.7)).is_empty());
    compare(&s_out, &p_out, behavior5(0, 0.7));
}

#[test]
fn entity_multiplicity_boundary_and_order_invariance() {
    // Stacked identical entities (e.g. 2 TNT minecarts on one rail).
    let mut s = schematic(3, 1, 1, 2);
    let mut p = schematic(1, 1, 1, 2);
    let cart = || make_entity("minecraft:tnt_minecart", [0.5, 0.0625, 0.5], CompoundTag::new());
    p.entities = Some(vec![cart(), cart()]);
    s.entities = Some(vec![
        // x=0: only 1 minecart -> 2/3 match
        make_entity("minecraft:tnt_minecart", [0.5, 0.0625, 0.5], CompoundTag::new()),
        // x=1: 2 minecarts -> 3/3 = 1.0 match
        make_entity("minecraft:tnt_minecart", [1.5, 0.0625, 0.5], CompoundTag::new()),
        make_entity("minecraft:tnt_minecart", [1.5, 0.0625, 0.5], CompoundTag::new()),
        // x=2: 3 minecarts -> 3/4 = 0.75 match (1 extra)
        make_entity("minecraft:tnt_minecart", [2.5, 0.0625, 0.5], CompoundTag::new()),
        make_entity("minecraft:tnt_minecart", [2.5, 0.0625, 0.5], CompoundTag::new()),
        make_entity("minecraft:tnt_minecart", [2.5, 0.0625, 0.5], CompoundTag::new()),
    ]);
    let m = search(s.clone(), &p, behavior5(0, 0.0));
    assert_eq!(m.len(), 3);
    assert_eq!(m[0].percent, 2.0 / 3.0);
    assert_eq!(m[1].percent, 1.0);
    assert_eq!(m[2].percent, 0.75);
    compare(&s, &p, behavior5(0, 0.0));
    compare(&s, &p, behavior5(0, 0.9));

    // Half-open window [ox, ox+pw) and two-phase Kuhn matching order invariance:
    // se_in at (1.0, 0, 0) and se_out at (1.0 - 5e-5, 0, 0) are both within EPS of pe at (0.0, 0, 0)
    // for origin x=1. Regardless of input order, pe must saturate se_in so extra_in_window == 0.
    let mut s2 = schematic(2, 1, 1, 2);
    let mut p2 = schematic(1, 1, 1, 2);
    p2.entities = Some(vec![make_entity("minecraft:cow", [0.0, 0.0, 0.0], CompoundTag::new())]);
    let se_in = make_entity("minecraft:cow", [1.0, 0.0, 0.0], CompoundTag::new());
    let se_out = make_entity("minecraft:cow", [1.0 - 5e-5, 0.0, 0.0], CompoundTag::new());
    s2.entities = Some(vec![se_in.clone(), se_out.clone()]);
    let a = search(s2.clone(), &p2, behavior5(0, 0.9));
    s2.entities = Some(vec![se_out, se_in]);
    let b = search(s2.clone(), &p2, behavior5(0, 0.9));
    same(&a, &b);
    assert_eq!(a.len(), 1);
    assert_eq!((a[0].x, a[0].percent), (1, 1.0));
    compare(&s2, &p2, behavior5(0, 0.9));

    // Non-finite coordinates must not panic.
    let mut s_nan = schematic(2, 1, 1, 2);
    let mut p_nan = schematic(1, 1, 1, 2);
    s_nan.entities = Some(vec![make_entity(
        "minecraft:cow",
        [f64::NAN, 0.0, f64::INFINITY],
        CompoundTag::new(),
    )]);
    p_nan.entities = Some(vec![make_entity(
        "minecraft:cow",
        [f64::NAN, 0.0, 0.0],
        CompoundTag::new(),
    )]);
    for t in [-0.5, 0.0, 0.5, 0.9, 1.0, f32::NAN] {
        compare(&s_nan, &p_nan, behavior5(0, t));
    }
}

#[test]
fn entity_stacked_slice_boundary_and_transient_tags() {
    // 2,000 stacked identical TNT minecarts must run fast with no recursion / stack overflow.
    let mut s = schematic(2, 1, 1, 2);
    let mut p = schematic(1, 1, 1, 2);
    let cart = make_entity("minecraft:tnt_minecart", [0.5, 0.0625, 0.5], CompoundTag::new());
    p.entities = Some(vec![cart.clone(); 2000]);
    let mut s_carts = vec![cart; 2000];
    for c in &mut s_carts {
        c.pos[0] += 1.0;
    }
    s.entities = Some(s_carts);
    let m = search(s, &p, behavior5(0, 0.99));
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].x, m[0].percent), (1, 1.0));

    // Exact X-slice rounding boundary: 0.00007000000000000001 - (-0.00003) == 1e-4.
    let mut sx = schematic(1, 1, 1, 2);
    let mut px = schematic(1, 1, 1, 2);
    px.entities = Some(vec![make_entity(
        "minecraft:cow",
        [0.00007000000000000001, 0.0, 0.0],
        CompoundTag::new(),
    )]);
    sx.entities = Some(vec![make_entity(
        "minecraft:cow",
        [-0.00003, 0.0, 0.0],
        CompoundTag::new(),
    )]);
    let m = search(sx.clone(), &px, behavior5(0, 0.9));
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].x, m[0].percent), (0, 1.0));
    compare(&sx, &px, behavior5(0, 0.9));

    // Paper/Spigot/1.21.5 transient entity fields and BE keepPacked are ignored.
    let mut s_paper = schematic(1, 1, 1, 2);
    let mut p_paper = schematic(1, 1, 1, 2);
    let mut be_p = CompoundTag::new();
    be_p.insert_str("CustomName", "box");
    be_p.insert("keepPacked", 1i8);
    let mut be_s = CompoundTag::new();
    be_s.insert_str("CustomName", "box");
    be_s.insert("keepPacked", 0i8);
    p_paper.block_entities.push(make_be("minecraft:chest", [0, 0, 0], be_p));
    s_paper.block_entities.push(make_be("minecraft:chest", [0, 0, 0], be_s));

    let mut ent_p = CompoundTag::new();
    ent_p.insert_str("CustomName", "guard");
    ent_p.insert("OnGround", 1i8);
    ent_p.insert("FallDistance", 0.0f32);
    ent_p.insert("Spigot.ticksLived", 10i32);
    ent_p.insert("block_pos", ::nbt::Tag::IntArray(vec![10, 64, 20]));
    let mut ent_s = CompoundTag::new();
    ent_s.insert_str("CustomName", "guard");
    ent_s.insert("OnGround", 0i8);
    ent_s.insert("FallDistance", 2.5f32);
    ent_s.insert("Spigot.ticksLived", 999i32);
    ent_s.insert("block_pos", ::nbt::Tag::IntArray(vec![-500, 70, 800]));
    ent_s.insert("Paper.SpawnReason", ::nbt::Tag::String("COMMAND".into()));
    p_paper.entities = Some(vec![make_entity("minecraft:armor_stand", [0.5, 0.0, 0.5], ent_p)]);
    s_paper.entities = Some(vec![make_entity("minecraft:armor_stand", [0.5, 0.0, 0.5], ent_s)]);

    let m = search(s_paper.clone(), &p_paper, behavior5(0, 0.99));
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].percent, 1.0);
    compare(&s_paper, &p_paper, behavior5(0, 0.99));
}

#[test]
fn entity_block_skip_soundness_large_patterns() {
    use super::entities::EntityIndex;
    let unit = Shape { w: 1, h: 1, l: 1 };
    let cases = [
        // 256^3 pattern, 9 matched entities, 2 extra schematic entities, threshold 0.1
        (16_777_216usize, 9usize, 2usize, 15_099_502i32, 0.1f32),
        // 2^24 + 1 boundary cases across thresholds
        (16_777_217, 0, 2, 16_777_216, 0.0),
        (16_777_217, 0, 2, 15_099_495, 0.1),
        (67_108_867, 0, 2, 33_554_433, 0.5),
        (268_435_471, 0, 2, 26_843_553, 0.9),
    ];
    for (blocks, p_count, extra, block_mismatches, threshold) in cases {
        let p_ents = vec![
            make_entity("minecraft:cow", [0.5, 0.0, 0.5], CompoundTag::new());
            p_count
        ];
        let mut s_ents = p_ents.clone();
        s_ents.extend(vec![
            make_entity("minecraft:pig", [0.5, 0.0, 0.5], CompoundTag::new());
            extra
        ]);
        let idx = EntityIndex::new(&s_ents, &p_ents, unit, blocks);
        let accepted = idx.score_counts(0, 0, 0, block_mismatches, p_count, extra, threshold);
        let bound = idx.block_skip(threshold);
        if accepted.is_some() {
            assert!(
                block_mismatches < bound,
                "block_skip={bound} pruned accepted match m_b={block_mismatches} for blocks={blocks} t={threshold}"
            );
        }
    }
}

#[test]
fn entity_matching_vs_brute_force() {
    use super::entities::{EntityIndex, ENTITY_POS_EPS};
    let mut rng = Rng(0xbadc_0ffe);
    let shape = Shape { w: 1, h: 1, l: 1 };

    // Independent brute-force solver maximizing (matched_in, matched_total) over all assignments.
    fn brute_force(
        p: &[schemsearch_files::Entity],
        s: &[schemsearch_files::Entity],
        ox: f64,
    ) -> (usize, usize) {
        let in_win: Vec<bool> = s
            .iter()
            .map(|e| {
                e.pos[0] >= ox
                    && e.pos[0] < ox + 1.0
                    && e.pos[1] >= 0.0
                    && e.pos[1] < 1.0
                    && e.pos[2] >= 0.0
                    && e.pos[2] < 1.0
            })
            .collect();
        let in_total = in_win.iter().filter(|&&b| b).count();
        let mut best = (0usize, 0usize); // (matched_in, matched_total)
        let mut used = vec![false; s.len()];
        fn rec(
            pi: usize,
            p: &[schemsearch_files::Entity],
            s: &[schemsearch_files::Entity],
            in_win: &[bool],
            ox: f64,
            used: &mut [bool],
            cur_in: usize,
            cur_tot: usize,
            best: &mut (usize, usize),
        ) {
            if pi == p.len() {
                if (cur_in, cur_tot) > *best {
                    *best = (cur_in, cur_tot);
                }
                return;
            }
            // Option: leave p[pi] unmatched.
            rec(pi + 1, p, s, in_win, ox, used, cur_in, cur_tot, best);
            for si in 0..s.len() {
                if used[si] || s[si].id != p[pi].id {
                    continue;
                }
                if (s[si].pos[0] - (ox + p[pi].pos[0])).abs() <= ENTITY_POS_EPS
                    && (s[si].pos[1] - p[pi].pos[1]).abs() <= ENTITY_POS_EPS
                    && (s[si].pos[2] - p[pi].pos[2]).abs() <= ENTITY_POS_EPS
                {
                    used[si] = true;
                    rec(
                        pi + 1,
                        p,
                        s,
                        in_win,
                        ox,
                        used,
                        cur_in + usize::from(in_win[si]),
                        cur_tot + 1,
                        best,
                    );
                    used[si] = false;
                }
            }
        }
        rec(0, p, s, &in_win, ox, &mut used, 0, 0, &mut best);
        (best.1, in_total - best.0)
    }

    let xs = [-6e-5, 0.0, 5e-5, 1e-4, 0.5, 1.0 - 5e-5, 1.0];
    for _ in 0..500 {
        let pn = rng.pick(5);
        let sn = rng.pick(6);
        let mut p = Vec::with_capacity(pn);
        let mut s = Vec::with_capacity(sn);
        for _ in 0..pn {
            let id = if rng.pick(2) == 0 { "minecraft:a" } else { "minecraft:b" };
            p.push(make_entity(id, [xs[rng.pick(xs.len())], 0.0, 0.0], CompoundTag::new()));
        }
        for _ in 0..sn {
            let id = if rng.pick(2) == 0 { "minecraft:a" } else { "minecraft:b" };
            s.push(make_entity(id, [1.0 + xs[rng.pick(xs.len())], 0.0, 0.0], CompoundTag::new()));
        }
        let idx = EntityIndex::new(&s, &p, shape, 1);
        assert_eq!(idx.match_origin(1, 0, 0), brute_force(&p, &s, 1.0));
    }
}

#[test]
fn tuning_variants_with_be_and_entities() {
    let mut s = schematic(24, 4, 4, 5);
    let mut p = schematic(4, 3, 3, 5);
    for (i, id) in s.block_data.iter_mut().enumerate() {
        *id = (i % 4) as i32;
    }
    let shape = Shape::from(&s);
    for (i, id) in p.block_data.iter_mut().enumerate() {
        let row = i / 4;
        *id = s.block_data[shape.index(7 + i % 4, row / 3, row % 3)];
    }
    let mut d = CompoundTag::new();
    d.insert_str("Text1", "hello");
    p.block_entities.push(make_be("minecraft:sign", [1, 1, 1], d.clone()));
    s.block_entities.push(make_be("minecraft:sign", [8, 1, 1], d.clone()));
    p.entities = Some(vec![make_entity("minecraft:armor_stand", [1.5, 0.0, 1.5], d.clone())]);
    s.entities = Some(vec![
        make_entity("minecraft:armor_stand", [8.5, 0.0, 1.5], d),
        make_entity("minecraft:cow", [2.5, 0.0, 1.5], CompoundTag::new()),
    ]);
    for flags in [0, 1, 2, 4, 8, 16, 24] {
        for threshold in [-0.5, 0.5, 0.9] {
            let b = behavior5(flags, threshold);
            let expected = search_reference(s.clone(), &p, b);
            for (_, t) in variants() {
                same(&expected, &search_tuned(&s, &p, b, &t));
            }
        }
    }
}

#[test]
fn worldedit_v2_entity_offset_roundtrip_search() {
    let build_we_v2 = |w: i16, offset: [i32; 3], world_entity_pos: [f64; 3]| {
        let mut root = CompoundTag::new();
        root.insert("Version", 2i32);
        root.insert("DataVersion", 2586i32);
        root.insert("Width", w);
        root.insert("Height", 1i16);
        root.insert("Length", 1i16);
        root.insert("Offset", ::nbt::Tag::IntArray(offset.to_vec()));
        root.insert("PaletteMax", 1i32);
        let mut palette = CompoundTag::new();
        palette.insert("minecraft:stone", 0i32);
        root.insert_compound_tag("Palette", palette);
        root.insert("BlockData", ::nbt::Tag::ByteArray(vec![0i8; w as usize]));
        let mut meta = CompoundTag::new();
        meta.insert("WEOffsetX", 0i32);
        meta.insert("FAWEVersion", 0i32);
        root.insert_compound_tag("Metadata", meta);
        let mut ent = CompoundTag::new();
        ent.insert_str("Id", "minecraft:armor_stand");
        ent.insert(
            "Pos",
            ::nbt::Tag::List(world_entity_pos.into_iter().map(::nbt::Tag::Double).collect()),
        );
        root.insert_compound_tag_vec("Entities", [ent]);
        let mut bytes = Vec::new();
        ::nbt::encode::write_gzip_compound_tag(&mut bytes, &root).unwrap();
        SpongeSchematic::load_bytes(&bytes).unwrap()
    };

    // Schematic saved at world offset [100, 64, -50], entity at local x=2.5 (world x=102.5).
    let schem = build_we_v2(4, [100, 64, -50], [102.5, 64.0, -49.5]);
    // Pattern saved at a completely different world offset [-300, 12, 400], entity at local x=0.5.
    let pat = build_we_v2(1, [-300, 12, 400], [-299.5, 12.0, 400.5]);

    let m = search(schem, &pat, behavior5(0, 0.99));
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].x, m[0].y, m[0].z, m[0].percent), (2, 0, 0, 1.0));
}

#[test]
fn seeded_differential_block_entities_and_entities() {
    let mut r = Rng(0xfeed_face);
    for case in 0..2_000 {
        let flags = r.pick(32) as u8;
        let w = 1 + r.pick(4) as u16;
        let h = 1 + r.pick(2) as u16;
        let l = 1 + r.pick(3) as u16;
        let extra = [0, 1, 2, 32][r.pick(4)];
        let mut s = schematic(w + extra, h + r.pick(2) as u16, l + r.pick(2) as u16, 7);
        let mut p = schematic(w, h, l, 7);
        for id in &mut s.block_data {
            *id = r.pick(7) as i32;
        }
        let shape = Shape::from(&s);
        let origin = r.pick(extra as usize + 1);
        for (i, id) in p.block_data.iter_mut().enumerate() {
            let row = i / w as usize;
            *id = if r.pick(5) == 0 {
                r.pick(7) as i32
            } else {
                s.block_data
                    [shape.index(origin + i % w as usize, row / l as usize, row % l as usize)]
            };
        }
        // Exercise missing air / missing block classes under ignore_block_data + BEs.
        if case % 10 == 0 {
            for id in &mut s.block_data {
                if *id == 2 || *id == 3 {
                    *id = 0;
                }
            }
            s.palette.remove("minecraft:air");
        } else if case % 10 == 1 {
            for id in &mut s.block_data {
                if *id == 2 || *id == 3 || *id == 6 {
                    *id = 0;
                }
            }
        }

        let make_rand_nbt = |r: &mut Rng| {
            let mut c = CompoundTag::new();
            match r.pick(4) {
                0 => {}
                1 => {
                    c.insert_str("k", if r.pick(2) == 0 { "a" } else { "b" });
                }
                2 => {
                    c.insert("v", r.pick(3) as i32);
                    c.insert("UUID", ::nbt::Tag::IntArray(vec![r.pick(100) as i32]));
                }
                _ => {
                    c.insert("f", if r.pick(2) == 0 { -0.0f32 } else { 0.0f32 });
                }
            }
            c
        };

        let be_count_p = r.pick(4);
        for _ in 0..be_count_p {
            let x = r.pick(w as usize) as i32;
            let y = r.pick(h as usize) as i32;
            let z = r.pick(l as usize) as i32;
            let id = if r.pick(2) == 0 {
                "minecraft:chest"
            } else {
                "minecraft:sign"
            };
            let data = make_rand_nbt(&mut r);
            p.block_entities.push(make_be(id, [x, y, z], data.clone()));
            if r.pick(3) != 0 {
                s.block_entities
                    .push(make_be(id, [origin as i32 + x, y, z], data));
            }
        }
        let extra_s_be = r.pick(4);
        for _ in 0..extra_s_be {
            let x = r.pick(s.width as usize) as i32;
            let y = r.pick(s.height as usize) as i32;
            let z = r.pick(s.length as usize) as i32;
            let data = make_rand_nbt(&mut r);
            s.block_entities.push(make_be("minecraft:chest", [x, y, z], data));
        }

        let mut p_ents = Vec::new();
        let mut s_ents = Vec::new();
        let ent_count_p = r.pick(4);
        for _ in 0..ent_count_p {
            let px = r.pick(w as usize) as f64 + [0.0, 0.5, 0.25][r.pick(3)];
            let py = r.pick(h as usize) as f64;
            let pz = r.pick(l as usize) as f64 + [0.0, 0.5][r.pick(2)];
            let id = if r.pick(2) == 0 {
                "minecraft:armor_stand"
            } else {
                "minecraft:tnt_minecart"
            };
            let data = make_rand_nbt(&mut r);
            p_ents.push(make_entity(id, [px, py, pz], data.clone()));
            if r.pick(3) != 0 {
                let jitter = if r.pick(2) == 0 { 1e-6 } else { -1e-6 };
                s_ents.push(make_entity(
                    id,
                    [origin as f64 + px + jitter, py, pz],
                    data,
                ));
            }
        }
        let extra_s_ent = r.pick(4);
        for _ in 0..extra_s_ent {
            let sx = r.pick(s.width as usize) as f64 + [0.0, 0.5][r.pick(2)];
            let sy = r.pick(s.height as usize) as f64;
            let sz = r.pick(s.length as usize) as f64 + [0.0, 0.5][r.pick(2)];
            let id = ["minecraft:cow", "minecraft:armor_stand", "minecraft:tnt_minecart"][r.pick(3)];
            let data = make_rand_nbt(&mut r);
            s_ents.push(make_entity(id, [sx, sy, sz], data));
        }
        if !p_ents.is_empty() {
            p.entities = Some(p_ents);
        }
        if !s_ents.is_empty() {
            s.entities = Some(s_ents);
        }

        let threshold = [
            -0.5,
            0.0,
            0.5,
            0.75,
            0.9,
            1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ][r.pick(9)];
        let b = behavior5(flags, threshold);
        compare(&s, &p, b);
    }
}
