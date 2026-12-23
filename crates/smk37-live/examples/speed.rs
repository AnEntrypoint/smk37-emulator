use smk37_live::builds::Build;
use smk37_live::keyboard::{Keyboard, Setup};
use smk37_live::steps::{self, Player};
use std::collections::HashMap;
use std::time::Instant;

const SLICE: u32 = 2_000;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let build = Build::of(Some(&a[1])).unwrap();
    let steps = steps::read(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
    let sampled = a.get(3).is_some_and(|w| w == "functions");
    let mut functions: Vec<(u32, String)> = build.symbols.lines().filter_map(|l| { let w: Vec<&str> = l.split_whitespace().collect(); (w.len() > 4 && w.contains(&"F")).then(|| (u32::from_str_radix(w[0], 16).ok(), w[w.len() - 1].to_string())) }).filter_map(|(at, n)| Some((at?, n))).collect();
    functions.sort();
    let named = |pc: u32| functions[..functions.partition_point(|f| f.0 <= pc)].last().map_or(format!("{pc:x}"), |f| f.1.clone());
    let mut k = Keyboard::on(&build.package, None, Setup::default()).unwrap();
    k.m.cpu.profile = sampled;
    let mut player = Player::into(std::path::Path::new("/tmp"));
    let mut spent: HashMap<(usize, u32), f64> = HashMap::new();
    let end = steps.last().unwrap().at_us;
    let mut next = 0;
    let began = Instant::now();
    while k.microseconds() < end {
        while next < steps.len() && steps[next].at_us <= k.microseconds() {
            if matches!(steps[next].words[0].as_str(), "key" | "button" | "analog" | "knob" | "velocity" | "midi") { player.step(&mut k, &steps[next]).unwrap(); }
            next += 1;
        }
        if !sampled { k.run_until(k.microseconds() + 1000).unwrap(); continue; }
        let slice = Instant::now();
        k.m.run(SLICE).unwrap();
        let took = slice.elapsed().as_secs_f64();
        *spent.entry((0, k.m.cpu.pc)).or_default() += took / 2.0;
        if let Some(c) = &k.m.cpu1 { *spent.entry((1, c.pc)).or_default() += took / 2.0; }
    }
    let took = began.elapsed().as_secs_f64();
    println!("{:.1} s emulated in {took:.1} s: {:.2} times real time", end as f64 / 1e6, end as f64 / 1e6 / took);
    if !sampled { return; }
    for (core, cpu) in [(0, Some(&k.m.cpu)), (1, k.m.cpu1.as_ref())] {
        let mut by: HashMap<String, f64> = HashMap::new();
        for ((c, pc), t) in &spent { if *c == core { *by.entry(named(*pc)).or_default() += t; } }
        let mut by: Vec<_> = by.into_iter().collect();
        by.sort_by(|a, b| b.1.total_cmp(&a.1));
        println!("core {core}: {}", by.iter().take(25).map(|(n, t)| format!("{n} {:.1} %", t * 200.0 / took)).collect::<Vec<_>>().join(", "));
        println!("  {}", cpu.map(|c| c.jit_profile_json()).unwrap_or_default());
    }
}
