use smk37_live::builds::Build;
use smk37_live::keyboard::{Keyboard, Setup};
use smk37_live::steps::{self, Player};
use std::collections::HashMap;

const SLICE_CYCLES: u32 = 5_000;
const KEPT_US: u64 = 30_000;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let build = Build::of(Some(&a[1])).unwrap();
    let steps = steps::read(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
    let mut functions: Vec<(u32, String)> = build.symbols.lines().filter_map(|l| { let w: Vec<&str> = l.split_whitespace().collect(); (w.len() > 4 && w.contains(&"F")).then(|| (u32::from_str_radix(w[0], 16).ok(), w[w.len() - 1].to_string())) }).filter_map(|(at, n)| Some((at?, n))).collect();
    functions.sort();
    let named = |pc: u32| functions[..functions.partition_point(|f| f.0 <= pc)].last().map_or(format!("{pc:x}"), |f| f.1.clone());
    let mut k = Keyboard::on(&build.package, None, Setup { battery: a.get(3).is_some_and(|b| b == "--battery"), ..Default::default() }).unwrap();
    let mut player = Player::into(std::path::Path::new("/tmp"));
    let (mut next, mut starved, mut told) = (0, 0, 0u64);
    let mut trail: std::collections::VecDeque<(u64, u32, u32)> = Default::default();
    let end = steps.last().unwrap().at_us;
    while k.microseconds() < end {
        while next < steps.len() && steps[next].at_us <= k.microseconds() {
            if matches!(steps[next].words[0].as_str(), "key" | "button" | "analog" | "knob" | "cable" | "velocity" | "midi") { player.step(&mut k, &steps[next]).unwrap(); }
            next += 1;
        }
        k.m.run(SLICE_CYCLES).unwrap();
        let now = k.microseconds();
        trail.push_back((now, k.m.cpu.pc, k.m.cpu1.as_ref().map_or(0, |c| c.pc)));
        while trail.front().is_some_and(|t| t.0 + KEPT_US < now) { trail.pop_front(); }
        if k.starved() != starved && told == 0 { told = now; }
        if told > 0 && now >= told + KEPT_US {
            println!("{} missed from {told} us on, the {} ms from there:", k.starved() - starved, KEPT_US / 1000);
            starved = k.starved();
            told = 0;
            for core in 0..2 {
                let mut spent: HashMap<String, u32> = HashMap::new();
                for t in &trail { *spent.entry(named([t.1, t.2][core])).or_default() += 1; }
                let mut spent: Vec<_> = spent.into_iter().collect();
                spent.sort_by_key(|s| std::cmp::Reverse(s.1));
                println!("  core {core}: {}", spent.iter().take(8).map(|(n, c)| format!("{n} {:.1} %", *c as f32 * 100.0 / trail.len() as f32)).collect::<Vec<_>>().join(", "));
            }
        }
    }
    println!("{} missed", k.starved());
}
