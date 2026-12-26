//! Fixed, uniformly sampled existing CEPs. Run with `cargo run --release --example bench_lookup`.
use cep_core::{cep_exists, format_lookup_json, load_cities, lookup_row};
use std::{hint::black_box, time::Instant};

fn measure(label: &str, sample: &[(usize, String)], mut query: impl FnMut(usize, &str)) {
    for (n, digits) in &sample[..100] {
        query(*n, digits);
    }
    let mut times = Vec::with_capacity(3 * sample.len());
    for _ in 0..3 {
        for (n, digits) in sample {
            let start = Instant::now();
            query(*n, digits);
            times.push(start.elapsed().as_nanos());
        }
    }
    times.sort_unstable();
    println!(
        "{label} n={} p50={} ns p95={} ns mean={} ns",
        times.len(),
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times.iter().sum::<u128>() / times.len() as u128
    );
}

fn main() {
    let start = Instant::now();
    assert!(cep_exists(black_box(1_001_001)));
    println!("first_exists_ns={}", start.elapsed().as_nanos());
    if std::env::args().any(|a| a == "--cold-only") {
        return;
    }
    let mut seed = 1977_u64;
    let mut sample = Vec::new();
    while sample.len() < 4000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let n = usize::try_from((seed >> 32) % 100_000_000).unwrap();
        if cep_exists(n) {
            sample.push((n, format!("{n:08}")));
        }
    }
    let (dict, cities) = load_cities();
    let mut cache = None;
    measure("exists", &sample, |n, _| {
        black_box(cep_exists(n));
    });
    measure("row", &sample, |n, _| {
        black_box(lookup_row(n, &mut cache).unwrap());
    });
    measure("json", &sample, |n, digits| {
        black_box(format_lookup_json(&dict, &cities, &mut cache, n, digits));
    });
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        if let Some(peak) = status.lines().find(|s| s.starts_with("VmHWM:")) {
            println!("{peak}");
        }
    }
}
