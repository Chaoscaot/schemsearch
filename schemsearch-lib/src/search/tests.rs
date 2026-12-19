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
                for backend in backends() {
                    same(
                        &expected,
                        &C::run::<EQ>(
                            &plan,
                            &Tuning {
                                backend,
                                ..Tuning::default()
                            },
                        ),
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
