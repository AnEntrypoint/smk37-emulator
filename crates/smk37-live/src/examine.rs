use crate::builds::Build;
use crate::keyboard::BEGUN_BY_US;
use fm1_soc::check::{Checks, Finding, Kind, StackLimit, Symbol};
use fm1_soc::faults::{FaultKind, Faults};
use fm1_soc::machine::Machine;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Mutex;

const FIRST_FAULT_US: u64 = 1_000_000;
const STACKS: [(&str, &str, &str); 4] = [("main", "_ustack_lo", "_ustack_top"), ("interrupts", "_sstack_lo", "_sstack_top"), ("second core", "_cpu1_stacks_lo", "_cpu1_ustack_top"), ("second core's interrupts", "_cpu1_ustack_top", "_cpu1_sstack_top")];
const FLAGS: Range<usize> = 9..16;
const FOUND_WRONG: [Kind; 2] = [Kind::Race, Kind::LostUpdate];
const ONE_BLOCK_OF_32_FRAMES_US: f64 = 32.0 * 544.0 / 24.0;
const ONE_LOOP_FILLS_NEIGHBOURS: [&str; 2] = ["fm1_cstart", "smk_trim_key"];
const LONGEST_LIST: usize = 30;
const PIECES: [&str; 3] = ["twice", "never", "unread"];
const COUNTED_PIECES: &str = "jobs_count";
const BYTES_A_WORD: u32 = 4;

pub struct Wishes { pub checks: bool, pub goes_on: bool, pub faults: Option<u64>, pub until_us: u64, pub turn: Option<u32>, pub uneven: Option<u64>, pub from_us: u64 }

pub struct Examination { wishes: Wishes, package: Vec<u8>, symbols: Vec<Symbol>, stack_limits: Vec<StackLimit>, pieces: Vec<(&'static str, u32)>, seen: Mutex<Seen> }

#[derive(Default)]
struct Seen {
    runs: usize,
    findings: BTreeMap<(Kind, u32), Finding>,
    stacks: BTreeMap<(u8, Option<u8>, u32), (u32, u32)>,
    covered: Vec<Range<u32>>,
    waits: BTreeMap<(u8, u8), (String, u64, f64, String)>,
    faults: BTreeMap<String, usize>,
    pieces: BTreeMap<&'static str, u64>,
}

fn symbol(line: &str) -> Option<Symbol> {
    let flags = line.get(FLAGS)?;
    if flags.contains(['d', 'f']) { return None; }
    let words: Vec<&str> = line.split_whitespace().collect();
    let [.., section, size, name] = words[..] else { return None };
    let (address, size) = (u32::from_str_radix(words[0], 16).ok()?, u32::from_str_radix(size, 16).ok()?);
    (section != "*ABS*" && size > 0).then(|| Symbol { name: name.into(), address, size, is_code: flags.contains('F') })
}

fn counted_pieces(build: &Build) -> Vec<(&'static str, u32)> {
    let Some((at, bytes)) = build.symbol(COUNTED_PIECES).zip(build.size_of(COUNTED_PIECES)) else { return vec![] };
    (at..at + bytes).step_by(BYTES_A_WORD as usize).zip(PIECES).map(|(at, name)| (name, at)).collect()
}

impl Examination {
    pub fn of(build: &Build, wishes: Wishes) -> Examination {
        let limit = |&(name, low, high): &(&str, &str, &str)| Some(StackLimit { name: name.into(), low: build.symbol(low)?, high: build.symbol(high)? });
        Examination { wishes, package: build.package.clone(), symbols: build.symbols.lines().filter_map(symbol).collect(), stack_limits: STACKS.iter().filter_map(limit).collect(), pieces: counted_pieces(build), seen: Mutex::default() }
    }

    pub fn is_of(&self, package: &[u8]) -> bool { package == self.package }

    pub fn checks_from_us(&self) -> Option<u64> { self.wishes.checks.then_some(self.wishes.from_us) }

    pub fn injure(&self, m: &mut Machine) {
        if let Some(seed) = self.wishes.faults { Faults::from_seed(seed, &FaultKind::ALL, FIRST_FAULT_US..self.wishes.until_us.max(FIRST_FAULT_US + 1)).apply(m); }
    }

    pub fn begin(&self, m: &mut Machine, ours: bool) {
        let evenly = Checks::default().turn;
        let filled = self.symbols.iter().filter(|s| ours && ONE_LOOP_FILLS_NEIGHBOURS.contains(&s.name.as_str()));
        let accepted = filled.map(|s| (Kind::WroteOutside, s.address..s.address + s.size)).collect();
        m.check(Checks { late_us: ONE_BLOCK_OF_32_FRAMES_US, stop: !self.wishes.goes_on, accepted, symbols: if ours { self.symbols.clone() } else { vec![] }, stack_limits: if ours { self.stack_limits.clone() } else { vec![] }, turn: self.wishes.turn.unwrap_or(evenly), uneven: self.wishes.uneven, all_written: self.wishes.from_us > 0, ..Checks::default() });
    }

    pub fn end(&self, m: &mut Machine, ours: bool) {
        let mut seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if ours { for (name, at) in &self.pieces { *seen.pieces.entry(name).or_default() += fm1_core::Bus::read32(&mut m.soc, *at) as u64; } }
        seen.runs += 1;
        for f in m.findings() { seen.findings.entry((f.kind, f.pc)).and_modify(|known| (known.times, known.last_us) = (known.times + f.times, known.last_us.max(f.last_us))).or_insert_with(|| f.clone()); }
        for s in m.stacks() {
            let deepest = seen.stacks.entry((s.core, s.interrupt_level, s.from)).or_default();
            *deepest = (*deepest).max((s.depth(), s.pc));
        }
        for i in m.interrupts() {
            let longest = seen.waits.entry((i.core, i.source)).or_insert_with(|| (i.name.clone(), 0, 0.0, String::new()));
            longest.1 += i.taken;
            if i.longest_wait_us > longest.2 { (longest.2, longest.3) = (i.longest_wait_us, i.held_up_by.clone()); }
        }
        seen.covered = joined(seen.covered.drain(..).chain(m.covered()).collect());
        if let Some(faults) = m.faults() { for (at_us, what) in faults.happened() { *seen.faults.entry(format!("at {at_us} us {what}")).or_default() += 1; } }
    }

    fn function(&self, at: u32) -> String {
        self.symbols.iter().find(|s| s.is_code && at.wrapping_sub(s.address) < s.size).map_or_else(|| format!("{at:#010x}"), |s| s.name.clone())
    }

    fn never_run(&self, covered: &[Range<u32>]) -> Vec<&str> {
        let ran = |s: &Symbol| { let i = covered.partition_point(|r| r.end <= s.address); covered.get(i).is_some_and(|r| r.start < s.address + s.size) };
        self.symbols.iter().filter(|s| s.is_code && !ran(s)).map(|s| s.name.as_str()).collect()
    }

    pub fn saw_nothing(&self) -> bool { self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).runs == 0 }

    pub fn told(&self) -> (bool, String, Value) {
        let seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let wrong = |f: &&Finding| f.stops || FOUND_WRONG.contains(&f.kind) || matches!(f.kind, Kind::InterruptLost | Kind::InterruptLate) && f.last_us > BEGUN_BY_US;
        let mut findings: Vec<&Finding> = seen.findings.values().collect();
        findings.sort_by_key(|f| (!wrong(f), f.at_us));
        let right = !findings.iter().any(wrong) && seen.pieces.values().all(|n| *n == 0);
        let mut text: String = seen.faults.iter().map(|(what, times)| format!("fault {what}, in {times} of {} starts\n", seen.runs)).collect();
        if !seen.pieces.is_empty() { text += &format!("{} pieces of a block: {}\n", if seen.pieces.values().all(|n| *n == 0) { "ok   " } else { "WRONG" }, seen.pieces.iter().map(|(name, n)| format!("{name} {n}")).collect::<Vec<_>>().join(", ")); }
        let functions = self.symbols.iter().filter(|s| s.is_code).count();
        let never = self.never_run(&seen.covered);
        if self.wishes.checks {
            let unsure = findings.iter().filter(|f| f.kind == Kind::IndexedOutside).count();
            for f in findings.iter().filter(|f| f.kind != Kind::IndexedOutside).take(LONGEST_LIST) { text += &format!("{} {:?}, {} times: {}\n", if wrong(f) { "WRONG" } else { "note " }, f.kind, f.times, f.text); }
            if findings.len() - unsure > LONGEST_LIST { text += &format!("and {} more with --json\n", findings.len() - unsure - LONGEST_LIST); }
            if unsure > 0 { text += &format!("{unsure} stores reach one variable from the start of another, which compilers do on purpose; --json lists them\n"); }
            for ((core, level, from), (depth, pc)) in &seen.stacks {
                let of = self.stack_limits.iter().find(|l| l.low < *from && *from <= l.high).map_or(String::new(), |l| format!(" of {} ({})", from - l.low, l.name));
                text += &format!("stack core {core}{} from {from:#010x}: {depth} bytes{of}, deepest in {}\n", level.map_or(String::new(), |l| format!(" interrupt level {l}")), self.function(*pc));
            }
            for ((core, _), (name, taken, wait, by)) in &seen.waits { text += &format!("interrupt core {core} {name}: taken {taken} times, waited {wait:.1} us at most, held up by {by}\n"); }
            text += &format!("{} findings; {} of {functions} functions ran\n", findings.len(), functions - never.len());
        }
        let json = json!({
            "right": right, "starts": seen.runs, "pieces": seen.pieces, "faults": seen.faults,
            "findings": findings.iter().map(|f| json!({"kind": format!("{:?}", f.kind), "wrong": wrong(f), "stops": f.stops, "at_us": f.at_us, "last_us": f.last_us, "core": f.core, "pc": f.pc, "function": self.function(f.pc), "address": f.address, "times": f.times, "text": f.text})).collect::<Vec<_>>(),
            "stacks": seen.stacks.iter().map(|((core, level, from), (depth, pc))| json!({"core": core, "interrupt_level": level, "from": from, "bytes": depth, "deepest_in": self.function(*pc)})).collect::<Vec<_>>(),
            "interrupts": seen.waits.iter().map(|((core, source), (name, taken, wait, by))| json!({"core": core, "source": source, "name": name, "taken": taken, "longest_wait_us": wait, "held_up_by": by})).collect::<Vec<_>>(),
            "covered": seen.covered.iter().map(|r| [r.start, r.end]).collect::<Vec<_>>(), "functions": functions, "never_run": never,
        });
        (right, text, json)
    }
}

fn joined(mut ranges: Vec<Range<u32>>) -> Vec<Range<u32>> {
    ranges.sort_by_key(|r| r.start);
    let mut out: Vec<Range<u32>> = vec![];
    for r in ranges {
        match out.last_mut().filter(|last| r.start <= last.end) { Some(last) => last.end = last.end.max(r.end), None => out.push(r) }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTING: &str = "02000120 l     F .text\t00000008 first\n02000128 g     F .text\t00000008 second\n01c08044 l     O .data\t00000004 counter\n01c08048 l       .bss\t00000004 bare\n01c00000 l    d  .ram_text\t00000000 .ram_text\n01c77700         *ABS*\t00000000 _ustack_lo\n01c7a700         *ABS*\t00000000 _ustack_top\n";

    fn examination() -> Examination {
        let build = Build { name: String::new(), package: vec![], symbols: LISTING.into(), folder: Default::default(), asked_as: String::new() };
        Examination::of(&build, Wishes { checks: true, goes_on: false, faults: None, until_us: 0, turn: None, uneven: None, from_us: 0 })
    }

    #[test]
    fn symbols_with_a_size_are_objects_and_the_stack_has_its_limits() {
        let e = examination();
        assert_eq!(e.symbols.iter().map(|s| (s.name.as_str(), s.size, s.is_code)).collect::<Vec<_>>(), [("first", 8, true), ("second", 8, true), ("counter", 4, false), ("bare", 4, false)]);
        assert_eq!(e.stack_limits.iter().map(|l| (l.name.as_str(), l.low, l.high)).collect::<Vec<_>>(), [("main", 0x01c7_7700, 0x01c7_a700)]);
    }

    #[test]
    fn a_piece_done_twice_is_wrong_and_older_packages_count_none() {
        assert!(examination().pieces.is_empty());
        let build = Build { name: String::new(), package: vec![], symbols: format!("{LISTING}01c08050 g     O .bss\t0000000c jobs_count\n"), folder: Default::default(), asked_as: String::new() };
        let mut m = Machine::from_image([0u8; 64].to_vec(), fm1_soc::XIP_BASE, &Default::default());
        for (word, right) in [(None, true), (Some(0), false), (Some(1), false), (Some(2), false)] {
            let e = Examination::of(&build, Wishes { checks: true, goes_on: false, faults: None, until_us: 0, turn: None, uneven: None, from_us: 0 });
            for i in 0..3 { fm1_core::Bus::write32(&mut m.soc, 0x01c0_8050 + 4 * i, (Some(i) == word) as u32); }
            e.end(&mut m, true);
            assert_eq!(e.told().0, right);
            let of_another = Examination::of(&build, Wishes { checks: true, goes_on: false, faults: None, until_us: 0, turn: None, uneven: None, from_us: 0 });
            of_another.end(&mut m, false);
            assert!(of_another.told().0);
        }
    }

    #[test]
    fn a_function_counts_as_run_from_its_first_instruction() {
        let e = examination();
        assert_eq!(e.never_run(&[0x0200_0126..0x0200_0128]), ["second"]);
        assert_eq!(e.never_run(&[]), ["first", "second"]);
        assert_eq!(e.never_run(&joined(vec![0x0200_0128..0x0200_012a, 0x0200_0120..0x0200_0128])), Vec::<&str>::new());
    }

    #[test]
    fn what_a_real_chip_would_not_do_is_wrong() {
        let mut m = Machine::from_image([0xf7, 0x9f].repeat(1 << 16), fm1_soc::XIP_BASE, &Default::default());
        let e = examination();
        e.begin(&mut m, true);
        m.cpu.pc = 0x10;
        assert!(m.run(100).is_err());
        e.end(&mut m, true);
        let (right, text, json) = e.told();
        assert!(!right && text.starts_with("WRONG") && json["findings"][0]["wrong"] == true, "{text}");
    }
}
