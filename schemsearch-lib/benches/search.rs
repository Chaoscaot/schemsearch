use schemsearch_files::SpongeSchematic as S;
use schemsearch_lib::{search::tuning::*, Match, SearchBehavior};
use std::{
    fs,
    hint::black_box,
    path::PathBuf,
    time::{Duration, Instant},
};

const RUNS: usize = 15;
fn paths(dir: &str) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(format!("../tests/{dir}"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "schem"))
        .collect();
    files.sort();
    files
}

fn check(got: &[Match], expected: &[Match]) {
    let bits = |m: &Match| (m.x, m.y, m.z, m.percent.to_bits());
    assert_eq!(got.len(), expected.len());
    assert!(got.iter().map(bits).eq(expected.iter().map(bits)));
}

fn main() {
    let files: Vec<_> = ["warships", "wargears", ""]
        .into_iter()
        .flat_map(paths)
        .map(|p| {
            let start = Instant::now();
            let data = S::load(&p).unwrap();
            (p, data, start.elapsed())
        })
        .collect();
    let mut cases = Vec::new();
    for corpus in ["warships", "wargears", "GreyFly"] {
        cases.push(("gray_castle_complex", corpus, "", 0.9));
    }
    for (flags, t) in [
        ("", 0.5),
        ("", 0.99),
        ("d", 0.9),
        ("a", 0.9),
        ("A", 0.9),
        ("aA", 0.9),
        ("da", 0.9),
    ] {
        cases.push(("gray_castle_complex", "warships", flags, t));
    }
    cases.extend([
        ("gray_castle_complex", "GreyFly", "", 0.997),
        ("iron_block", "both", "", 0.9),
        ("endstone_large", "both", "", 0.9),
        ("endstone", "simple", "", 0.9),
        ("Pattern", "Random", "d", 0.9),
    ]);
    println!("case,variant,min_ms,median_ms,min_ns_per_origin,median_ns_per_origin,speedup,load_ms,compact_ms,plan_kernel_ms");
    eprintln!("|case|variant|min ms|median ms|min ns/origin|median ns/origin|speedup|load ms|compact ms|plan + kernel ms|");
    eprintln!("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|");
    for (pattern, corpus, flags, threshold) in cases {
        let name = format!("{pattern}/{corpus}/{flags}/{threshold}");
        let (_, p, _) = files
            .iter()
            .find(|(path, _, _)| path.file_stem().unwrap() == pattern)
            .unwrap();
        let mut load = Duration::ZERO;
        let inputs: Vec<_> = files
            .iter()
            .filter(|(path, _, _)| {
                let path = path.to_string_lossy();
                if corpus == "both" {
                    path.contains("warships") || path.contains("wargears")
                } else {
                    path.contains(corpus)
                }
            })
            .map(|(_, data, time)| {
                load += *time;
                data
            })
            .collect();
        let origins = inputs
            .iter()
            .map(|s| {
                [
                    (s.width, p.width),
                    (s.height, p.height),
                    (s.length, p.length),
                ]
                .into_iter()
                .map(|(a, b)| (i64::from(a) - i64::from(b) + 1).max(0))
                .product::<i64>()
            })
            .sum::<i64>() as f64;
        assert!(origins > 0.);
        let b = SearchBehavior {
            ignore_block_data: flags.contains('d'),
            ignore_air: flags.contains('a'),
            air_as_any: flags.contains('A'),
            threshold,
            ignore_block_entities: false,
            ignore_entities: false,
            invalid_nbt: false,
        };
        let expected: Vec<_> = inputs
            .iter()
            .map(|&s| search_reference(s.clone(), p, b))
            .collect();
        let mut baseline = 0.;
        let mut compact = Vec::new();
        let mut kernel = Vec::new();
        for (id, t) in
            std::iter::once(("V0", None)).chain(variants().into_iter().map(|(id, t)| (id, Some(t))))
        {
            if let Some(t) = t {
                for (&s, results) in inputs.iter().zip(&expected) {
                    check(&search_tuned(s, p, b, &t), results)
                }
            }
            let mut times = Vec::new();
            for _ in 0..RUNS {
                let mut elapsed = Duration::ZERO;
                for &s in &inputs {
                    // Prepare owned input outside the timer so every variant includes input drop.
                    let owned = s.clone();
                    let start = Instant::now();
                    let out = match t {
                        None => search_reference(owned, p, b),
                        Some(t) => {
                            let res = search_tuned(&owned, p, b, &t);
                            drop(owned);
                            res
                        }
                    };
                    black_box(&out);
                    elapsed += start.elapsed();
                }
                times.push(elapsed.as_secs_f64() * 1000.);
            }
            times.sort_by(f64::total_cmp);
            let min = times[0];
            let med = times[RUNS / 2];
            if id == "V0" {
                baseline = med
            }
            let speed = baseline / med;
            let per = 1e6 / origins;
            let extra = if id == "V6" {
                for _ in 0..RUNS {
                    let mut a = Duration::ZERO;
                    let mut k = Duration::ZERO;
                    for &s in &inputs {
                        let (out, prep, scan) = profile(s, p, b, &t.unwrap());
                        black_box(out);
                        a += prep;
                        k += scan;
                    }
                    compact.push(a);
                    kernel.push(k);
                }
                compact.sort();
                kernel.sort();
                format!(
                    "{:.6},{:.6},{:.6}",
                    load.as_secs_f64() * 1000.,
                    compact[RUNS / 2].as_secs_f64() * 1000.,
                    kernel[RUNS / 2].as_secs_f64() * 1000.
                )
            } else {
                ",,".to_owned()
            };
            let row = format!(
                "{name},{id},{min:.6},{med:.6},{:.3},{:.3},{speed:.3},{extra}",
                min * per,
                med * per
            );
            println!("{row}");
            eprintln!("|{}|", row.replace(',', "|"));
        }
    }
}
