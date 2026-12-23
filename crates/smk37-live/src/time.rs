use crate::chip::{Chip, Names, Spent, REGISTERS_GIVEN};
use crate::picture;
use crate::{crew, picture::SIDE};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const TURNS_WITHOUT_END: u64 = 10_000_000;
const DEEPEST_USE: usize = 16;
const FUNCTIONS_TOLD: usize = 20;
const WIRE_BITS_A_MICROSECOND: f64 = 12.0;
const BYTES_BEFORE_THE_DOTS: usize = 11;
const WIRE_STARTS_AFTER_US: f64 = 10.0;
const SENT: &str = "sent";

type Line = (usize, Vec<String>);

enum Given { Number(u32), Clock }
enum Turns { Times(u64), While(u32), During(f64) }
enum Every { Turn(u64), Microseconds(usize, f64) }
struct Label { name: String, only_if: Option<(u32, String)> }
enum Step {
    Call { name: String, entry: u32, given: Vec<Given>, label: Label, aside: bool },
    Repeat(Turns, Vec<Step>),
    Every(Every, Box<Step>),
    If { mask: u32, set: bool, then: Box<Step> },
    Pause(f64),
    Send { rect: u32, dots: u32 },
    Picture(String),
    Section(String),
    Read { name: String, at: u32, count: usize, floats: bool },
    Limit { label: String, us: f64 },
}

pub struct Job { name: String, steps: Vec<Step> }

fn number(word: &str) -> Option<u32> {
    if let Some(hex) = word.strip_prefix("0x") { return u32::from_str_radix(hex, 16).ok(); }
    if word.contains('.') { return word.parse::<f32>().ok().map(f32::to_bits); }
    word.parse::<u32>().ok().or_else(|| word.parse::<i32>().ok().map(|n| n as u32))
}

fn opens(line: &Line) -> bool { matches!(line.1[0].as_str(), "repeat" | "given") || line.1.iter().skip(1).any(|w| w == "repeat") && matches!(line.1[0].as_str(), "if" | "unless" | "every") }

fn end_of(lines: &[Line], from: usize) -> Result<usize, String> {
    let mut depth = 0;
    for (i, line) in lines.iter().enumerate().skip(from) {
        depth += opens(line) as i32 - (line.1[0] == "end") as i32;
        if depth == 0 { return Ok(i); }
    }
    Err(format!("line {}: its end is missing", lines[from].0))
}

struct Pattern { parameters: Vec<String>, lines: Vec<Line> }

fn written_out(lines: &[Line], patterns: &HashMap<String, Pattern>, depth: usize) -> Result<Vec<Line>, String> {
    let mut out = vec![];
    for (n, w) in lines {
        if w[0] != "use" { out.push((*n, w.clone())); continue; }
        let pattern = w.get(1).and_then(|name| patterns.get(name)).ok_or_else(|| format!("line {n}: nothing is given with this name"))?;
        if pattern.parameters.len() != w.len() - 2 { return Err(format!("line {n}: it takes {} values", pattern.parameters.len())); }
        if depth == DEEPEST_USE { return Err(format!("line {n}: it uses itself")); }
        let filled: Vec<Line> = pattern.lines.iter().map(|(n, line)| (*n, line.iter().map(|word| {
            pattern.parameters.iter().position(|p| word.strip_prefix('$') == Some(p.as_str())).map_or_else(|| word.clone(), |i| w[i + 2].clone())
        }).collect())).collect();
        out.extend(written_out(&filled, patterns, depth + 1)?);
    }
    Ok(out)
}

fn prepared(text: &str) -> Result<Vec<Line>, String> {
    let all: Vec<Line> = text.lines().enumerate().map(|(n, l)| (n + 1, l.split_whitespace().map(String::from).collect::<Vec<_>>())).filter(|l| !l.1.is_empty()).collect();
    let (mut plain, mut patterns, mut i) = (vec![], HashMap::new(), 0);
    while i < all.len() {
        if all[i].1[0] == "given" {
            let end = end_of(&all, i)?;
            let name = all[i].1.get(1).ok_or_else(|| format!("line {}: given needs a name", all[i].0))?;
            patterns.insert(name.clone(), Pattern { parameters: all[i].1[2..].to_vec(), lines: all[i + 1..end].to_vec() });
            i = end;
        } else { plain.push(all[i].clone()); }
        i += 1;
    }
    written_out(&plain, &patterns, 0)
}

struct Reader<'a> { names: &'a Names, lines: std::iter::Peekable<std::vec::IntoIter<Line>>, clocks: usize }

impl Reader<'_> {
    fn given(&self, word: &str) -> Result<Given, String> {
        if word == "$ms" { return Ok(Given::Clock); }
        number(word).map(Given::Number).or_else(|| self.names.address(word).ok().map(Given::Number)).ok_or_else(|| format!("{word} is neither a number nor a symbol"))
    }

    fn call(&self, w: &[&str]) -> Result<Step, String> {
        let name = *w.first().ok_or("call needs a function")?;
        let ends = w.iter().position(|x| matches!(*x, "as" | "aside")).unwrap_or(w.len());
        let given = w[1..ends].iter().map(|x| self.given(x)).collect::<Result<Vec<_>, _>>()?;
        if given.len() > REGISTERS_GIVEN { return Err(format!("{name}: only the first {REGISTERS_GIVEN} arguments travel in registers")); }
        let plain = |name: &str| Label { name: name.into(), only_if: None };
        let (label, rest) = match &w[ends..] {
            ["as", drawn, "if", mask, "else", other, rest @ ..] => (Label { name: drawn.to_string(), only_if: Some((bits(mask)?, other.to_string())) }, rest),
            ["as", label, rest @ ..] => (plain(label), rest),
            rest => (plain(name), rest),
        };
        let aside = match rest { [] => false, ["aside"] => true, more => return Err(format!("{} is not understood here", more.join(" "))) };
        Ok(Step::Call { name: name.into(), entry: self.names.address(name)?, given, label, aside })
    }

    fn read_back(&self, what: &str, floats: bool) -> Result<Step, String> {
        let (symbol, count) = what.split_once(':').and_then(|(s, n)| Some((s, n.parse().ok()?))).ok_or_else(|| format!("{what} is not symbol:count"))?;
        Ok(Step::Read { name: symbol.into(), at: self.names.address(symbol)?, count, floats })
    }

    fn step(&mut self, w: &[&str]) -> Result<Step, String> {
        Ok(match w {
            ["call", rest @ ..] => self.call(rest)?,
            ["repeat", "while", mask] => Step::Repeat(Turns::While(bits(mask)?), self.until_end()?),
            ["repeat", "for", ms, "ms"] => Step::Repeat(Turns::During(amount(ms)? * 1000.0), self.until_end()?),
            ["repeat", n] => Step::Repeat(Turns::Times(whole(n)?), self.until_end()?),
            ["every", ms, "ms", then @ ..] => {
                self.clocks += 1;
                Step::Every(Every::Microseconds(self.clocks, amount(ms)? * 1000.0), Box::new(self.step(then)?))
            }
            ["every", n, then @ ..] => Step::Every(Every::Turn(whole(n)?.max(1)), Box::new(self.step(then)?)),
            ["if", mask, then @ ..] => Step::If { mask: bits(mask)?, set: true, then: Box::new(self.step(then)?) },
            ["unless", mask, then @ ..] => Step::If { mask: bits(mask)?, set: false, then: Box::new(self.step(then)?) },
            ["pause", us] => Step::Pause(amount(us)?),
            ["send", rect, dots] => Step::Send { rect: self.names.address(rect)?, dots: self.names.address(dots)? },
            ["picture", name] if !name.contains(['/', '\\']) => Step::Picture(name.to_string()),
            ["section", name @ ..] => Step::Section(name.join(" ")),
            ["read", what] => self.read_back(what, false)?,
            ["floats", what] => self.read_back(what, true)?,
            ["limit", label, us] => Step::Limit { label: label.to_string(), us: amount(us)? },
            other => return Err(format!("\"{}\" is not known", other.join(" "))),
        })
    }

    fn next(&mut self) -> Result<Option<Step>, String> {
        let Some((n, words)) = self.lines.next() else { return Ok(None) };
        let w: Vec<&str> = words.iter().map(String::as_str).collect();
        self.step(&w).map(Some).map_err(|why| if why.starts_with("line ") { why } else { format!("line {n}: {why}") })
    }

    fn until_end(&mut self) -> Result<Vec<Step>, String> {
        let mut inside = vec![];
        while self.lines.peek().is_some_and(|l| l.1[0] != "end") { inside.extend(self.next()?); }
        self.lines.next().ok_or("its end is missing")?;
        Ok(inside)
    }
}

fn bits(word: &str) -> Result<u32, String> { number(word).ok_or_else(|| format!("{word} is not a number")) }
fn whole(word: &str) -> Result<u64, String> { word.parse().map_err(|_| format!("{word} is not a whole number")) }
fn amount(word: &str) -> Result<f64, String> { word.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.0).ok_or_else(|| format!("{word} is not an amount")) }

pub fn script(text: &str, names: &Names) -> Result<Vec<Job>, String> {
    let mut reader = Reader { names, lines: prepared(text)?.into_iter().peekable(), clocks: 0 };
    let mut jobs = vec![];
    while let Some(line) = reader.lines.peek() {
        let mut job = Job { name: String::new(), steps: vec![] };
        if line.1[0] == "job" {
            job.name = line.1[1..].join(" ");
            reader.lines.next();
        }
        while reader.lines.peek().is_some_and(|l| l.1[0] != "job") { job.steps.extend(reader.next()?); }
        jobs.push(job);
    }
    if jobs.is_empty() { return Err("the script has nothing in it".into()); }
    Ok(jobs)
}

pub fn one_call(words: &[String], times: u64) -> String { format!("repeat {times}\ncall {}\nend\n", words.join(" ")) }

#[derive(Default)]
struct Tally { count: u64, sum: f64, most: f64 }

struct Section { name: String, began: f64, took: f64, calls: Vec<(String, Tally)> }

impl Section {
    fn add(&mut self, label: &str, us: f64) {
        let i = self.calls.iter().position(|c| c.0 == label).unwrap_or_else(|| { self.calls.push((label.into(), Tally::default())); self.calls.len() - 1 });
        let t = &mut self.calls[i].1;
        (t.count, t.sum, t.most) = (t.count + 1, t.sum + us, t.most.max(us));
    }
    fn as_json(&self) -> Value {
        let calls: Map<String, Value> = self.calls.iter().map(|(name, t)| (name.clone(), json!({"count": t.count, "sum_us": t.sum, "mean_us": t.sum / t.count as f64, "most_us": t.most}))).collect();
        json!({"section": self.name, "took_us": self.took, "calls": calls})
    }
}

struct Run<'a> {
    chip: Chip,
    clock: f64,
    result: u32,
    last_at: HashMap<usize, f64>,
    sections: Vec<Section>,
    glass: Vec<u8>,
    folder: &'a Path,
    files: Vec<PathBuf>,
    reads: Map<String, Value>,
    limits: Vec<(String, f64)>,
}

struct Turn { number: u64, loop_began: f64 }

impl Run<'_> {
    fn new_section(&mut self, name: String) {
        self.close_section();
        self.sections.push(Section { name, began: self.clock, took: 0.0, calls: vec![] });
    }
    fn close_section(&mut self) {
        let now = self.clock;
        if let Some(s) = self.sections.last_mut() { s.took = now - s.began; }
        self.sections.retain(|s| !s.calls.is_empty());
    }
    fn tell(&mut self, label: &str, us: f64) {
        if self.sections.is_empty() { self.sections.push(Section { name: String::new(), began: self.clock, took: 0.0, calls: vec![] }); }
        if let Some(s) = self.sections.last_mut() { s.add(label, us); }
    }

    fn send(&mut self, rect: u32, dots: u32) -> Result<(), String> {
        let [x, y, w, h] = <[u8; 4]>::try_from(self.chip.bytes(rect, 4)?).map_err(|_| "rect")?.map(usize::from);
        if w * h == 0 || x + w > SIDE || y + h > SIDE { return Err(format!("the piece {w} x {h} at {x}, {y} is not on the screen")); }
        let colours: Vec<[u8; 3]> = self.chip.bytes(dots, 2 * w * h)?.chunks(2).map(|d| picture::rgb(u16::from_be_bytes([d[0], d[1]]) as u32)).collect();
        for (i, colour) in colours.iter().enumerate() {
            let at = ((y + i / w) * SIDE + x + i % w) * 3;
            self.glass[at..at + 3].copy_from_slice(colour);
        }
        let us = (BYTES_BEFORE_THE_DOTS + 2 * w * h) as f64 * 8.0 / WIRE_BITS_A_MICROSECOND + WIRE_STARTS_AFTER_US;
        self.tell(SENT, us);
        self.clock += us;
        Ok(())
    }

    fn repeat(&mut self, turns: &Turns, inside: &[Step]) -> Result<(), String> {
        let began = self.clock;
        for number in 0..TURNS_WITHOUT_END {
            match turns {
                Turns::Times(n) if number >= *n => return Ok(()),
                Turns::During(us) if self.clock - began >= *us => return Ok(()),
                Turns::While(mask) if number > 0 && self.result & mask == 0 => return Ok(()),
                _ => {}
            }
            self.play(inside, &Turn { number, loop_began: began })?;
        }
        Err(format!("a repeat does not end after {TURNS_WITHOUT_END} turns"))
    }

    fn step(&mut self, step: &Step, turn: &Turn) -> Result<(), String> {
        match step {
            Step::Call { name, entry, given, label, aside } => {
                let ms = (self.clock / 1000.0) as u32;
                let given: Vec<u32> = given.iter().map(|g| match g { Given::Number(n) => *n, Given::Clock => ms }).collect();
                let us = self.chip.call(*entry, &given, !aside).map_err(|why| format!("{name}: {why}"))?;
                self.result = self.chip.result();
                let label = match &label.only_if { Some((mask, other)) if self.result & mask == 0 => other, _ => &label.name };
                self.tell(label, us);
                if !aside { self.clock += us; }
            }
            Step::Repeat(turns, inside) => self.repeat(turns, inside)?,
            Step::Every(Every::Turn(n), then) => if turn.number % n == 0 { self.step(then, turn)?; },
            Step::Every(Every::Microseconds(id, us), then) => {
                let last = self.last_at.get(id).copied().filter(|at| *at >= turn.loop_began).unwrap_or(turn.loop_began);
                if self.clock - last > *us {
                    self.last_at.insert(*id, self.clock);
                    self.step(then, turn)?;
                }
            }
            Step::If { mask, set, then } => if (self.result & mask != 0) == *set { self.step(then, turn)?; },
            Step::Pause(us) => self.clock += us,
            Step::Send { rect, dots } => self.send(*rect, *dots)?,
            Step::Picture(name) => {
                let path = self.folder.join(format!("{name}.png"));
                std::fs::create_dir_all(self.folder).and_then(|_| std::fs::write(&path, picture::png(SIDE, SIDE, &self.glass))).map_err(|e| format!("{}: {e}", path.display()))?;
                self.files.push(path);
            }
            Step::Section(name) => self.new_section(name.clone()),
            Step::Read { name, at, count, floats } => {
                let bytes = self.chip.bytes(*at, if *floats { count.saturating_mul(4) } else { *count })?;
                let value = if *floats { json!(bytes.chunks(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect::<Vec<_>>()) } else { json!(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()) };
                self.reads.insert(name.clone(), value);
            }
            Step::Limit { label, us } => self.limits.push((label.clone(), *us)),
        }
        Ok(())
    }

    fn play(&mut self, steps: &[Step], turn: &Turn) -> Result<(), String> { steps.iter().try_for_each(|s| self.step(s, turn)) }

    fn beyond_the_limits(&self) -> Vec<String> {
        self.limits.iter().filter_map(|(label, us)| {
            let most = self.sections.iter().flat_map(|s| &s.calls).filter(|c| c.0 == *label).map(|c| c.1.most).reduce(f64::max);
            match most {
                None => Some(format!("{label} has a limit and is never called")),
                Some(most) if most > *us => Some(format!("{label} takes {most:.2} us, more than {us}")),
                _ => None,
            }
        }).collect()
    }
}

pub struct Done { name: String, sections: Vec<Section>, wrong: Vec<String>, files: Vec<PathBuf>, reads: Map<String, Value>, spent: Vec<Spent> }

fn play(image: &[u8], job: &Job, folder: &Path) -> Result<Done, String> {
    let mut run = Run { chip: Chip::with(image)?, clock: 0.0, result: 0, last_at: HashMap::new(), sections: vec![], glass: vec![0; SIDE * SIDE * 3], folder, files: vec![], reads: Map::new(), limits: vec![] };
    let end = run.play(&job.steps, &Turn { number: 0, loop_began: 0.0 });
    run.close_section();
    let wrong = end.err().into_iter().chain(run.beyond_the_limits()).collect();
    Ok(Done { name: job.name.clone(), sections: run.sections, wrong, files: run.files, reads: run.reads, spent: run.chip.spent() })
}

pub fn run(image: &[u8], jobs: &[Job], folder: &Path, players: usize) -> Result<Vec<Done>, String> {
    crew::each(players, jobs, |job| play(image, job, folder)).into_iter().map(|d| d.and_then(|d| d)).collect()
}

fn functions(done: &Done, names: &Names) -> Vec<(String, f64)> {
    let mut sums: HashMap<&str, u64> = HashMap::new();
    for s in &done.spent { *sums.entry(names.around(s.at).0).or_default() += s.ticks; }
    let all = sums.values().sum::<u64>().max(1) as f64;
    let mut order: Vec<(String, f64)> = sums.into_iter().map(|(name, ticks)| (name.to_string(), 100.0 * ticks as f64 / all)).collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    order.truncate(FUNCTIONS_TOLD);
    order
}

pub fn as_json(all: &[Done], names: &Names) -> Value {
    json!(all.iter().map(|d| json!({
        "job": d.name, "right": d.wrong.is_empty(), "wrong": d.wrong, "sections": d.sections.iter().map(Section::as_json).collect::<Vec<_>>(), "read": d.reads, "files": d.files,
        "functions": functions(d, names).into_iter().map(|(name, percent)| json!({"function": name, "percent": percent})).collect::<Vec<_>>(),
    })).collect::<Vec<_>>())
}

pub fn right(all: &[Done]) -> bool { all.iter().all(|d| d.wrong.is_empty()) }

pub fn as_text(all: &[Done]) -> String {
    let mut out = String::from("mean/most in microseconds\n");
    for d in all {
        for s in &d.sections {
            let title: Vec<&str> = [d.name.as_str(), s.name.as_str()].into_iter().filter(|t| !t.is_empty()).collect();
            let calls: Vec<String> = s.calls.iter().map(|(name, t)| format!("{name} {:.2}/{:.2} x {}", t.sum / t.count as f64, t.most, t.count)).collect();
            out += &format!("{}{}{}\n", title.join(", "), if title.is_empty() { "" } else { ": " }, calls.join(", "));
        }
        for (name, value) in &d.reads { out += &format!("  {name} {value}\n"); }
        for path in &d.files { out += &format!("  {}\n", path.display()); }
        for why in &d.wrong { out += &format!("FAIL {} {why}\n", d.name); }
    }
    out
}

fn address_of(line: &str) -> Option<u32> { line.trim_start().split_once(':').and_then(|(at, _)| u32::from_str_radix(at, 16).ok()) }

pub fn listing(done: &Done, names: &Names, disassembly: Option<&str>) -> String {
    let all = done.spent.iter().map(|s| s.ticks).sum::<u64>().max(1) as f64;
    let cost = |s: &Spent| format!("{:7.3} {:9}", 100.0 * s.ticks as f64 / all, s.times);
    let Some(text) = disassembly else {
        return done.spent.iter().map(|s| { let (name, after) = names.around(s.at); format!("{} {:08x} {name}+{after:#x}\n", cost(s), s.at) }).collect();
    };
    let spent: HashMap<u32, &Spent> = done.spent.iter().map(|s| (s.at, s)).collect();
    text.lines().map(|line| format!("{} {line}\n", address_of(line).and_then(|at| spent.get(&at)).map_or_else(|| " ".repeat(17), |s| cost(s)))).collect()
}

pub fn first(all: &[Done]) -> &Done { &all[0] }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chip::ANSWERS_42;

    const TABLE: &str = "01c00000 g F .text 00000006 answer\n01c00000 g F .text 00000006 second\n";

    fn played(text: &str) -> Result<Vec<Done>, String> {
        let names = Names::read(TABLE)?;
        run(&ANSWERS_42, &script(text, &names)?, Path::new("."), 2)
    }

    #[test]
    fn a_script_counts_calls_by_name_and_starts_every_job_anew() {
        let done = played("given played n label\njob with $n\nrepeat 6\nevery $n call answer 1 2.5 as rare aside\ncall answer $ms as $label\nend\nend\nuse played 3 a\nuse played 2 b\n").unwrap();
        let counts: Vec<_> = done.iter().map(|d| (d.name.as_str(), d.sections[0].calls.iter().map(|c| (c.0.as_str(), c.1.count)).collect::<Vec<_>>())).collect();
        assert_eq!(counts, [("with 3", vec![("rare", 2), ("a", 6)]), ("with 2", vec![("rare", 3), ("b", 6)])]);
        assert!(right(&done));
    }

    #[test]
    fn results_steer_the_script_and_time_passes() {
        let done = played("section one\nrepeat while 1\ncall answer as odd if 1 else even\nend\nsection two\nrepeat for 2 ms\nevery 1 ms call answer as late aside\ncall answer aside\nif 2 pause 300\nunless 2 pause 9000\nend\nread answer:2\nlimit even 0.001\nlimit nobody 1").unwrap();
        let calls = |s: usize| done[0].sections[s].calls.iter().map(|c| (c.0.as_str(), c.1.count)).collect::<Vec<_>>();
        assert_eq!((calls(0), calls(1)), (vec![("even", 1)], vec![("answer", 7), ("late", 1)]));
        assert_eq!((done[0].reads["answer"].as_str(), done[0].wrong.len()), (Some("40e0"), 2));
    }

    #[test]
    fn what_is_wrong_in_a_script_is_said_with_its_line() {
        for (text, line) in [("call answer\ncall nobody", "line 2"), ("repeat 3\ncall answer", "line 1"), ("given a\nuse a\nend\nuse a", "line 2"), ("call answer 1 2 3 4 5", "line 1"), ("dance", "line 1"), ("call answer $far", "line 1")] {
            assert!(played(text).err().unwrap().starts_with(line), "{text}");
        }
        assert!(played("").is_err());
    }

    #[test]
    fn the_benches_in_the_description_can_be_read() {
        let names = ["setup", "notes", "track", "effects", "mix", "loops", "view", "piece", "start", "knob"].iter().map(|n| format!("01c00000 F bench_{n}\n")).collect::<String>() + "01c00100 O rect\n01c00200 O pixels\n";
        let names = Names::read(&names).unwrap();
        let described = |title: &str| {
            let text = include_str!("../../../docs/TIME.md").split(title).nth(1).unwrap().split("\n## ").next().unwrap();
            text.lines().filter_map(|l| l.strip_prefix("    ")).filter(|l| !l.starts_with("jq ")).map(|l| format!("{l}\n")).collect::<String>()
        };
        let sound = script(&described("## The sound's bench"), &names).unwrap();
        assert_eq!((sound.len(), sound[8].name.as_str()), (9, "style 0 busy 2 drums 12"));
        assert_eq!(script(&described("## The screen's bench"), &names).unwrap().len(), 1);
    }

    #[test]
    fn the_listing_stands_beside_the_disassembly() {
        let names = Names::read(TABLE).unwrap();
        let done = played("call answer").unwrap();
        let text = listing(&done[0], &names, Some("01c00000 <answer>:\n 1c00000:\t40 e0 2a 00 \tr0 = 42\n 1c00006:\tnop\n"));
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("     ") && lines[1].contains(" 1  1c00000:") && lines[2].starts_with("     "), "{text}");
        assert_eq!(listing(&done[0], &names, None).lines().count(), 2);
    }
}
