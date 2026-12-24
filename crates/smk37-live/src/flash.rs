use crate::boot;
use crate::builds::{self, Build};
use crate::crew;
use crate::keyboard::{CHIP_EVERY_FIRMWARE_KNOWS, Handover, Keyboard, Setup, Write, OCTAVE_DOWN, OCTAVE_UP, PATCH};
use crate::picture;
use crate::update::{self, Served};
use fm1_soc::{fwsc, Action};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

type Span = std::ops::Range<usize>;

const SECTOR: usize = 4096;
const FLASH: usize = 1 << 20;
const BOOTLOADER: Span = 0..0x4000;
const CALIBRATION: Span = 0xC0000..0xC3000;
const CALIBRATION_RECORD: Span = 0xC1000..0xC122C;
const CALIBRATION_COPY: usize = 0xFF000;
const FIRST_STARTED: Span = 0xEA000..0xEB000;
const FIRST_STARTED_MARK: Span = 0xEAFF8..0xEB000;
const GUARDED: [Span; 4] = [BOOTLOADER, CALIBRATION, FIRST_STARTED, CALIBRATION_COPY..FLASH];
const ALREADY_IN_THE_FLASH: &[u8] = &[];
const PAIRING_AND_CALIBRATION: Span = 0xC0000..0xC2000;
const ERASED_WITHOUT_THE_MARK: Span = 0xC0000..0xD0000;
const SETTINGS_OF_MELODEES: Span = 0xC2000..0xFF000;
const DATA_OF_V016: Span = 0xC0000..0xEB000;
const KEPT_BY_EVERY_LOADER: Span = 0xC0000..FLASH;
const SETTINGS_OF_THE_MAKER: Span = 0x9D000..0xC0000;
const ANOTHER_OWNER: (usize, &[u8]) = (0xC2000, b"FELU");
const CALIBRATED: &[u8] = b"trimdat\0";
const WHEELS_OF_THIS_KEYBOARD: Span = 0xC2060..0xC2086;
const SETS_OF_OURS: Span = 0xEB000..0xF4000;
const COPY_HEAD: usize = 16;
const COPY_SPAN: Span = CALIBRATION_COPY..CALIBRATION_COPY + COPY_HEAD + 0x22C;
const RESTORED: Span = 0x4000..FLASH;
const PROGRAM_AND_SETTINGS: Span = 0x4000..0xC0000;
const BACK_AFTER_A_RESTORE: [Span; 2] = [BOOTLOADER, KEPT_BY_EVERY_LOADER];
const APPLICATION: Span = 0x4000..0x93000;
const BODY: Span = 0x4000..0x9D000;
const COMMIT: Span = 0x91000..0x92000;
const STAGED: Span = 0xBB000..0xC0000;
const ADDRESS_AND_SUM: Span = 0xC0000..0xC000A;
const STAGED_BY_OLDER_MELODEES: Span = 0xE0000..0xE5000;
const STAGED_BY_V016_FOR_THEM: Span = 0xE6000..0xE9000;
const HEARD_ABOVE: u32 = 200;
const RAM_OF_A_BOOTLOADER: std::ops::Range<u32> = 0x01C0_1F00..0x01C0_8000;
const RUNS: &str = "runs";
const HALTS: &str = "halts";
const LIT_PIXELS: usize = 1000;
const NOTE_ON: u8 = 0x90;
const BASS_KEY: u8 = 20;
const DRUM_KEY: u8 = 0;
const STARTED_AFTER_MS: u64 = 6000;
const LOADER_STARTED_AFTER_MS: u64 = 3000;
const LONGEST_START_MS: u64 = 60_000;
const QUIET_AFTER_WRITING_US: u64 = 2_500_000;
const SECTORS_STAGED: u64 = 8;
const SECTORS_INSTALLED: u64 = 200;

const ORIGINALS: &str = "https://raw.githubusercontent.com/djStrombo/SMK-dee/5f80fcefe4c58ade53e73285eda30f4cacdf9af1/web/firmware";
const M_BOOTLOADER: Original = Original { file: "m-bootloader-3.1.boot", from: BOOTLOADER_RELEASE, there: "smk37-uboot.boot", sum: "01ff8ec6694b6bff565d228bc69b6e4c215e4838e49c757d8f9ed04f17637bb7" };
const SECONDS_TO_FETCH: &str = "900";
pub const KEPT_HERE: &str = "shelf";
const BOOTLOADER_RELEASE: &str = "https://github.com/jvitkauskas/m-bootloader/releases/download/v3.1";
struct Original { file: &'static str, from: &'static str, there: &'static str, sum: &'static str }
const V016: Original = Original { file: "stock-016.fwsc", from: ORIGINALS, there: "SMK-37_Elite_016.fwsc", sum: "b2ee38abfef3ae922e4eecdb8a551e14345300ae6f270265feacd33b6ef99cb6" };
const DEE: Original = Original { file: "smk-dee.fwsc", from: ORIGINALS, there: "smk-dee-elite.fwsc", sum: "2682685bb86919c9b585394134027d681e85eebe719864a0697274593e76d973" };
const MELODEE: Original = Original { file: "melodee.fwsc", from: ORIGINALS, there: "melodee-smk37-elite-v1.3.2.fwsc", sum: "4382c67a25cbe40a24bf8df41fa11413a74789ab8c3119114723d296493a49b9" };

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cuts { Places(usize), Everywhere, OnTheWayToOurs { share: usize, of: usize } }

impl Cuts {
    pub fn read(text: Option<&str>) -> Result<Cuts, String> {
        match text {
            None => Ok(Cuts::Places(7)),
            Some("all") => Ok(Cuts::Everywhere),
            Some(ours) if ours.starts_with("ours:") => ours[5..].split_once('/').and_then(|(share, of)| Some((share.parse().ok()?, of.parse().ok()?))).filter(|(share, of)| share < of).map(|(share, of)| Cuts::OnTheWayToOurs { share, of }).ok_or(format!("--cuts {ours}: ours:0/4 is the first of four shares")),
            Some(n) => n.parse().map(Cuts::Places).map_err(|_| format!("--cuts {n} is neither a number nor all")),
        }
    }
    fn among(self, states: usize) -> Vec<usize> {
        match self {
            Cuts::Everywhere => (0..states).collect(),
            Cuts::OnTheWayToOurs { share, of } => (share..states).step_by(of).collect(),
            Cuts::Places(n) => {
                let mut places: Vec<usize> = (1..=n).map(|i| states * i / (n + 1)).filter(|i| *i < states).collect();
                places.dedup();
                places
            }
        }
    }
}

pub struct Order<'a> { pub build: &'a Build, pub against: Option<&'a str>, pub cuts: Cuts, pub players: usize, pub setup: Setup }

#[derive(Default)]
struct Part { title: String, facts: Vec<(&'static str, Value)>, checks: Vec<(String, bool)>, writes: Vec<(&'static str, Vec<Value>)>, starts: Vec<Value> }

impl Part {
    fn new(title: impl Into<String>) -> Part { Part { title: title.into(), ..Default::default() } }
    fn expect(&mut self, what: impl Into<String>, right: bool) { self.checks.push((what.into(), right)); }
    fn fact(&mut self, name: &'static str, value: impl Into<Value>) { self.facts.push((name, value.into())); }
    fn right(&self) -> bool { self.checks.iter().all(|c| c.1) }
    fn ends(&mut self, end: Result<(), String>) { if let Err(why) = end { self.expect(why, false); } }
    fn as_json(&self) -> Value {
        json!({
            "title": self.title, "right": self.right(), "facts": self.facts.iter().map(|(n, v)| (n.to_string(), v.clone())).collect::<Map<_, _>>(),
            "checks": self.checks.iter().map(|(what, right)| json!({"what": what, "right": right})).collect::<Vec<_>>(),
            "writes": self.writes.iter().map(|(who, all)| json!({"by": who, "stretches": all})).collect::<Vec<_>>(),
        })
    }
    fn as_text(&self) -> String {
        let facts: Vec<String> = self.facts.iter().map(|(name, value)| format!("{name} {value}")).collect();
        let wrong: String = self.checks.iter().filter(|c| !c.1).map(|c| format!("       {}\n", c.0)).collect();
        format!("{} {}, {} checks{}{}\n{wrong}", if self.right() { "ok  " } else { "FAIL" }, self.title, self.checks.len(), if facts.is_empty() { "" } else { ": " }, facts.join(", "))
    }
}

fn together(writes: &[Write]) -> Vec<Value> {
    let mut out: Vec<(u64, u64, Option<usize>, u32)> = vec![];
    for w in writes {
        match out.last_mut() {
            Some(last) if last.2 == w.sector => { last.1 = w.at_us; last.3 += w.operations; }
            _ => out.push((w.at_us, w.at_us, w.sector, w.operations)),
        }
    }
    out.into_iter().map(|(from, to, sector, operations)| json!({"from_us": from, "to_us": to, "sector": sector.map(|s| format!("{s:#07x}")), "operations": operations})).collect()
}

fn rest(k: &mut Keyboard, ms: u64) -> Result<(), String> { k.run_until(k.microseconds() + ms * 1000) }

fn started(k: &mut Keyboard, ms: u64) -> Result<(), String> {
    rest(k, ms)?;
    for _ in 0..LONGEST_START_MS / 500 {
        if k.writes.last().is_none_or(|w| w.at_us + QUIET_AFTER_WRITING_US < k.microseconds()) { return Ok(()); }
        rest(k, 500)?;
    }
    Err(format!("its start still writes to the flash after {} s", LONGEST_START_MS / 1000))
}

pub fn guard(k: &mut Keyboard) { for span in GUARDED { k.guard(span.start, span.end); } }

fn sectors(touched: impl IntoIterator<Item = usize>) -> Value { json!(touched.into_iter().map(|at| format!("{at:#07x}")).collect::<Vec<_>>()) }

fn changed_in(span: Span, a: &[u8], b: &[u8]) -> Vec<usize> { sectors_that_differ(&a[span.clone()], &b[span.clone()]).into_iter().map(|at| at + span.start).collect() }

fn sectors_that_differ(a: &[u8], b: &[u8]) -> Vec<usize> { (0..a.len().min(b.len())).step_by(SECTOR).filter(|&at| a[at..at + SECTOR] != b[at..at + SECTOR]).collect() }

fn hear(part: &mut Part, demanded: bool, what: String, peak: u32) {
    if demanded { part.expect(format!("{what} sounds, peak {peak}"), peak > HEARD_ABOVE); }
    else if peak <= HEARD_ABOVE { part.expect(format!("{what} is silent, which only our own build must not be"), true); }
}

pub fn ordinary_session(k: &mut Keyboard, ours: bool) -> (bool, String, Value) {
    let mut part = Part::new("an ordinary session");
    let copy_of_the_calibration = CALIBRATION_COPY..FLASH;
    let copied_at_the_start = k.has_its_own_bootloader();
    for span in GUARDED.into_iter().filter(|s| (ours || *s != FIRST_STARTED) && !(copied_at_the_start && *s == copy_of_the_calibration)) { k.guard(span.start, span.end); }
    let end = (|| {
        rest(k, STARTED_AFTER_MS)?;
        if copied_at_the_start { k.guard(copy_of_the_calibration.start, copy_of_the_calibration.end); }
        part.fact("writes_while_starting", k.writes.len());
        for channel in 0..5u8 {
            let note = if channel == 4 { 36 } else { 60 };
            k.forget();
            k.send(&[0x90 | channel, note, 100]);
            rest(k, 400)?;
            k.send(&[0x80 | channel, note, 0]);
            hear(&mut part, ours, format!("channel {}", channel + 1), k.loudest());
            rest(k, 1500)?;
        }
        for key in [DRUM_KEY, BASS_KEY] {
            k.forget();
            k.key(key, true);
            rest(k, 300)?;
            hear(&mut part, ours, format!("key {}", key + 1), k.loudest());
            k.key(key, false);
            rest(k, 1500)?;
        }
        k.act(Action::Enc { enc: 0, clicks: 4 });
        rest(k, 500)?;
        k.button(PATCH, true);
        rest(k, 100)?;
        k.button(PATCH, false);
        rest(k, 4000)
    })();
    part.ends(end);
    part.expect(format!("the guarded sectors stay as they were {}", sectors(k.touched.clone())), k.touched.is_empty());
    let writes = together(&k.writes);
    let lines: String = writes.iter().map(|w| format!("  {:>9.1} ms  {}  {} operations\n", w["from_us"].as_f64().unwrap_or(0.0) / 1000.0, w["sector"].as_str().unwrap_or("nothing changed"), w["operations"])).collect();
    part.writes.push(("the firmware", writes));
    (part.right(), part.as_text() + &lines, part.as_json())
}

fn sum_of(path: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum").arg(path).output().map_err(|e| format!("sha256sum: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap_or("").into())
}

fn fetched(original: &Original) -> Result<PathBuf, String> {
    let folder = builds::shelf().join("originals");
    let path = folder.join(original.file);
    if path.exists() && sum_of(&path)? == original.sum { return Ok(path); }
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let on_the_way = folder.join(format!("{}.{}.part", original.file, std::process::id()));
    let address = format!("{}/{}", original.from, original.there);
    let got = Command::new("timeout").args([SECONDS_TO_FETCH, "curl", "-fsSL", "--retry", "3", "-o"]).arg(&on_the_way).arg(&address).status().map_err(|e| format!("curl: {e}"))?;
    let whole = got.success() && sum_of(&on_the_way)? == original.sum;
    let moved = if whole { std::fs::rename(&on_the_way, &path).map_err(|e| e.to_string()) } else { Err(format!("{address} did not come, or with another checksum")) };
    if moved.is_err() { let _ = std::fs::remove_file(&on_the_way); }
    moved.map(|_| path)
}

fn package_from(folder: &str, original: &Original) -> Result<Vec<u8>, String> {
    let own = Path::new(folder).join(original.file);
    let path = if folder != KEPT_HERE && own.exists() { own } else { fetched(original)? };
    std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn bootloader_from(asked: &str) -> Result<Vec<u8>, String> {
    let path = if asked == KEPT_HERE { fetched(&M_BOOTLOADER)? } else { PathBuf::from(asked) };
    std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
}

struct Named { name: &'static str, package: Vec<u8> }

struct Installed { title: String, to: usize, before: Vec<u8>, steps: Vec<Vec<(usize, Vec<u8>)>>, after: Vec<u8>, loader: Handover }

fn lay(flash: &mut [u8], step: &[(usize, Vec<u8>)]) { for (at, content) in step { flash[*at..at + content.len()].copy_from_slice(content); } }

impl Installed {
    fn state(&self, step: usize) -> Vec<u8> {
        let mut flash = self.before.clone();
        for s in &self.steps[..=step] { lay(&mut flash, s); }
        flash
    }
    fn tell_of_the_way(&self, part: &mut Part) {
        let (mut now, mut without_loader, mut half_with_mark) = (self.before.clone(), 0, 0);
        for step in &self.steps {
            lay(&mut now, step);
            without_loader += (now[STAGED] != self.before[STAGED]) as usize;
            half_with_mark += (now[COMMIT] == self.after[COMMIT] && now[COMMIT] != self.before[COMMIT] && now[BODY] != self.after[BODY]) as usize;
        }
        part.fact("states_on_the_way", self.steps.len());
        part.fact("without_the_staged_loader", without_loader);
        part.fact("half_written_with_a_mark", half_with_mark);
    }
}

fn has(flash: &[u8], at: usize, what: &[u8]) -> bool { flash[at..at + what.len()] == *what }

type Laid = (usize, Vec<u8>);

struct PlantedFault { name: &'static str, named_by: &'static str, plant: fn(&[u8], &[u8], Vec<Laid>) -> (Vec<u8>, Vec<Laid>) }

const PAIRING_LEFT: &str = "ours leaves the pairing at 0xC0000 as it was";
const CALIBRATION_LEFT: &str = "ours leaves the calibration at 0xC1000 as it was";
const COPY_LEFT: &str = "ours leaves 0xFF000 to 0xFFFFF as it was";
const IN_ORDER: &str = "first the place of the update loader, then the mark at 0x91000 erased, then the rest, 0x4000 erased and written last";
const OPENS_BY_ITSELF: &str = "download mode opens by itself after the cut";
const CUTS_IN_THE_REST: usize = 20;
const CUTS_IN_THE_FIRST_RUN: usize = 8;
const RECOVERY_ON_USB: &str = " Update\"";
const KEPT_BY_M_FLASHER: [(&str, Span); 3] = [("bootloader", BOOTLOADER), ("pairing", 0xC0000..0xC1000), ("calibration", 0xC1000..0xC2000)];
const SECTORS_BEHIND_OUR_CODE: usize = 10;
const A_LOOK_MS: u64 = 100;
const KEPT_ON_THE_WAY: [(&str, Span); 6] = [("bootloader", BOOTLOADER), ("settings", SETTINGS_OF_THE_MAKER.start..STAGED.start), ("pairing", 0xC0000..0xC1000), ("calibration", 0xC1000..0xC2000), ("wheels", WHEELS_OF_THIS_KEYBOARD), ("mark", FIRST_STARTED_MARK)];
const ALREADY_RIGHT: &str = "the restore erases no sector that is already right";
const RESTORED_LINES: [(&str, &[Span]); 9] = [
    ("the restore leaves the bootloader as it was", &[BOOTLOADER]),
    ("the restore brings all of V016's application", &[BODY]),
    ("the restore brings the maker's settings", &[SETTINGS_OF_THE_MAKER]),
    ("the restore brings the pairing", &[0xC0000..0xC1000]),
    ("the restore brings the calibration", &[0xC1000..0xC2000]),
    ("the restore brings the wheels at 0xC2060 and 0xC2080", &[WHEELS_OF_THIS_KEYBOARD]),
    ("the restore brings V016's mark at 0xEAFF8", &[FIRST_STARTED_MARK]),
    ("the restore brings V016's other data", &[0xC2000..WHEELS_OF_THIS_KEYBOARD.start, WHEELS_OF_THIS_KEYBOARD.end..FIRST_STARTED_MARK.start, FIRST_STARTED_MARK.end..CALIBRATION_COPY]),
    ("the restore brings 0xFF000 to 0xFFFFF", &[CALIBRATION_COPY..FLASH]),
];

const PLANTED: [PlantedFault; 17] = [
    PlantedFault { name: "one byte of the calibration changed after ours ran", named_by: CALIBRATION_LEFT, plant: |_, running, steps| (with_another_byte(running, 0xC1010), steps) },
    PlantedFault { name: "one byte of the pairing changed after ours ran", named_by: PAIRING_LEFT, plant: |_, running, steps| (with_another_byte(running, 0xC0003), steps) },
    PlantedFault { name: "one byte in 0xFF000 to 0xFFFFF changed after ours ran", named_by: COPY_LEFT, plant: |_, running, steps| (with_another_byte(running, 0xFF123), steps) },
    PlantedFault { name: "the wheels missing after the restore", named_by: RESTORED_LINES[5].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0xC2000, blank_in(home, 0xC2000, WHEELS_OF_THIS_KEYBOARD))) },
    PlantedFault { name: "the mark missing after the restore", named_by: RESTORED_LINES[6].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0xEA000, blank_in(home, 0xEA000, FIRST_STARTED_MARK))) },
    PlantedFault { name: "one sector of the application left as ours", named_by: RESTORED_LINES[1].0, plant: |home, running, steps| {
        let left = changed_in(BODY.start + SECTOR..BODY.end, home, running).into_iter().next();
        (running.to_vec(), steps.into_iter().filter(|s| Some(s.0) != left).collect())
    } },
    PlantedFault { name: "0x4000 written before the rest", named_by: IN_ORDER, plant: |_, running, mut steps| {
        steps.rotate_right(2);
        (running.to_vec(), steps)
    } },
    PlantedFault { name: "the erase of the mark left out", named_by: IN_ORDER, plant: |_, running, mut steps| {
        steps.remove(steps.iter().position(|s| s.0 == COMMIT.start).unwrap_or(0));
        (running.to_vec(), steps)
    } },
    PlantedFault { name: "a sector of the application written before the mark is erased", named_by: IN_ORDER, plant: |_, running, mut steps| {
        let early = steps.remove(steps.len() - 3);
        steps.insert(0, early);
        (running.to_vec(), steps)
    } },
    PlantedFault { name: "one byte in 0xFF000 to 0xFFFFF changed by the restore", named_by: RESTORED_LINES[8].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0xFF000, one_byte_off(home, 0xFF123))) },
    PlantedFault { name: "one byte of the bootloader changed by the restore", named_by: RESTORED_LINES[0].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0x3000, one_byte_off(home, 0x3007))) },
    PlantedFault { name: "a sector of the bootloader written again as it was", named_by: RESTORED_LINES[0].0, plant: |_, running, steps| (running.to_vec(), and_writes(steps, 0x3000, running[0x3000..0x4000].to_vec())) },
    PlantedFault { name: "one byte of the maker's settings changed by the restore", named_by: RESTORED_LINES[2].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0x9D000, one_byte_off(home, 0x9D010))) },
    PlantedFault { name: "one byte of the pairing changed by the restore", named_by: RESTORED_LINES[3].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0xC0000, one_byte_off(home, 0xC0003))) },
    PlantedFault { name: "one byte of the calibration changed by the restore", named_by: RESTORED_LINES[4].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0xC1000, one_byte_off(home, 0xC1010))) },
    PlantedFault { name: "one byte of the other data changed by the restore", named_by: RESTORED_LINES[7].0, plant: |home, running, steps| (running.to_vec(), and_writes(steps, 0xC5000, one_byte_off(home, 0xC5010))) },
    PlantedFault { name: "the calibration written again as it was", named_by: ALREADY_RIGHT, plant: |_, running, mut steps| {
        steps.insert(steps.len() - 2, (0xC1000, running[0xC1000..0xC2000].to_vec()));
        (running.to_vec(), steps)
    } },
];

fn with_another_byte(flash: &[u8], at: usize) -> Vec<u8> { let mut other = flash.to_vec(); other[at] ^= 0x5A; other }

fn one_byte_off(home: &[u8], at: usize) -> Vec<u8> { let from = at / SECTOR * SECTOR; with_another_byte(&home[from..from + SECTOR], at - from) }

fn blank_in(home: &[u8], sector: usize, span: Span) -> Vec<u8> {
    let mut content = home[sector..sector + SECTOR].to_vec();
    content[span.start - sector..span.end - sector].fill(0xFF);
    content
}

fn and_writes(mut steps: Vec<Laid>, at: usize, content: Vec<u8>) -> Vec<Laid> {
    steps.retain(|s| s.0 != at);
    steps.insert(steps.len() - 2, (at, content));
    steps
}

fn erased(at: usize) -> Laid { (at, vec![0xFF; SECTOR]) }

fn sector_of(flash: &[u8], at: usize) -> Laid { (at, flash[at..at + SECTOR].to_vec()) }

fn restoring(home: &[u8], now: &[u8]) -> Vec<Laid> {
    let (first, mark) = (RESTORED.start, COMMIT.start);
    let differ = unlike(&RESTORED, home, now);
    if differ.is_empty() { return vec![]; }
    let already_v016 = (!differ.contains(&first)).then(|| erased(first));
    let (loader, rest): (Vec<usize>, Vec<usize>) = differ.into_iter().filter(|at| *at != first && *at != mark).partition(|at| STAGED.contains(at));
    let from_home = |at: usize| sector_of(home, at);
    already_v016.into_iter().chain(loader.into_iter().map(from_home)).chain([erased(mark), from_home(mark)]).chain(rest.into_iter().map(from_home)).chain([erased(first), from_home(first)]).collect()
}

fn contiguous(sectors: &[usize]) -> Vec<Vec<usize>> {
    let mut runs: Vec<Vec<usize>> = vec![];
    for &at in sectors {
        match runs.last_mut() {
            Some(run) if run.last().is_some_and(|last| last + SECTOR == at) => run.push(at),
            _ => runs.push(vec![at]),
        }
    }
    runs
}

fn as_m_flasher_restores(home: &[u8], now: &[u8]) -> Vec<Laid> {
    contiguous(&unlike(&RESTORED, home, now)).into_iter().flat_map(|run| run.iter().map(|&at| erased(at)).chain(run.iter().map(|&at| sector_of(home, at))).collect::<Vec<_>>()).collect()
}

fn with_0x4000_erased_first(home: &[u8], now: &[u8]) -> Vec<Laid> {
    let first = RESTORED.start;
    std::iter::once(erased(first)).chain(unlike(&(first + SECTOR..FLASH), home, now).into_iter().map(|at| sector_of(home, at))).chain([sector_of(home, first)]).collect()
}

fn with_the_mark_left(home: &[u8], now: &[u8]) -> Vec<Laid> {
    let (loader, mut rest): (Vec<Laid>, Vec<Laid>) = restoring(home, now).into_iter().filter(|s| s.0 != COMMIT.start && s.0 != RESTORED.start).partition(|s| STAGED.contains(&s.0));
    let last_first = |s: &Laid| (!BODY.contains(&s.0), std::cmp::Reverse(s.0));
    rest.sort_by_key(last_first);
    loader.into_iter().chain(rest).collect()
}

fn out_of_order(home: &[u8], ran: &[u8], steps: &[Laid]) -> Vec<usize> {
    let (first, mark) = (RESTORED.start, COMMIT.start);
    let is_blank = |s: &Laid| s.1.iter().all(|b| *b == 0xFF);
    let starts_as_v016 = sector_of(home, first) == sector_of(ran, first);
    let way = match steps.split_first() {
        None => return vec![],
        Some((one, others)) if starts_as_v016 && one.0 == first && is_blank(one) => others,
        Some(_) if starts_as_v016 => return vec![first],
        Some(_) => steps,
    };
    let turn = |at: usize| if STAGED.contains(&at) { 0 } else if at == mark { 1 } else if at == first { 3 } else { 2 };
    let mut wrong: Vec<usize> = way.windows(2).filter(|w| turn(w[0].0) > turn(w[1].0)).map(|w| w[1].0).collect();
    for at in [mark, first] {
        let of_it: Vec<&Laid> = way.iter().filter(|s| s.0 == at).collect();
        if of_it.len() != 2 || !is_blank(of_it[0]) { wrong.push(at); }
    }
    wrong
}

fn after_steps(flash: &[u8], steps: &[Laid]) -> Vec<u8> {
    let mut now = flash.to_vec();
    for step in steps { lay(&mut now, std::slice::from_ref(step)); }
    now
}

fn written_though_right(ran: &[u8], steps: &[Laid]) -> Vec<usize> {
    let mut now = ran.to_vec();
    let mut told = vec![];
    for (at, content) in steps {
        if *at != RESTORED.start && *at != COMMIT.start && RESTORED.contains(at) && now[*at..at + SECTOR] == content[..] { told.push(*at); }
        lay(&mut now, &[(*at, content.clone())]);
    }
    told
}

fn unlike(span: &Span, a: &[u8], b: &[u8]) -> Vec<usize> {
    let mut at: Vec<usize> = span.clone().filter(|i| a[*i] != b[*i]).map(|i| i / SECTOR * SECTOR).collect();
    at.dedup();
    at
}

fn told_of_the_restore(home: &[u8], ran: &[u8], left: &[u8], steps: &[Laid]) -> Vec<(&'static str, Vec<usize>)> {
    let restored = after_steps(ran, steps);
    let mut told: Vec<(&str, Vec<usize>)> = [(PAIRING_LEFT, 0xC0000..0xC1000), (CALIBRATION_LEFT, 0xC1000..0xC2000), (COPY_LEFT, CALIBRATION_COPY..FLASH)].into_iter().map(|(line, span)| (line, unlike(&span, home, left))).collect();
    told.push((IN_ORDER, out_of_order(home, ran, steps)));
    told.push((ALREADY_RIGHT, written_though_right(ran, steps)));
    told.extend(RESTORED_LINES.iter().map(|(line, spans)| (*line, spans.iter().flat_map(|span| unlike(span, home, &restored)).collect())));
    if let Some((_, wrong)) = told.iter_mut().find(|t| t.0 == RESTORED_LINES[0].0) {
        wrong.extend(steps.iter().map(|s| s.0).filter(|at| !RESTORED.contains(at)));
        wrong.dedup();
    }
    told
}

struct End { told: String, answers: Vec<String>, opens: bool, left: Vec<u8> }

#[derive(Clone, Copy, Debug, PartialEq)]
enum Then { OursStarts, DownloadMode, NothingOfV016 }

struct Cut { name: String, after: usize, next_is_erased: bool, then: Then, started_once_restored: bool }

impl Cut {
    fn leaves(&self, running: &[u8], steps: &[Laid]) -> Vec<u8> {
        let mut half = after_steps(running, &steps[..self.after]);
        if self.next_is_erased { lay(&mut half, &[erased(steps[self.after].0)]); }
        half
    }
}

fn cuts_of_a_restore(steps: &[Laid]) -> Vec<Cut> {
    let loader = steps.iter().take_while(|s| STAGED.contains(&s.0)).count();
    let (rest, last) = (loader + 2, steps.len() - 2);
    let mut cuts: Vec<Cut> = (0..loader).flat_map(|n| [(n, true), (n + 1, false)]).map(|(after, next_is_erased)| Cut { name: format!("after {after} of {loader} sectors of the update loader's place{}", if next_is_erased { ", the next one erased" } else { "" }), after, next_is_erased, then: Then::OursStarts, started_once_restored: false }).collect();
    cuts.push(Cut { name: "with the mark erased".into(), after: loader + 1, next_is_erased: false, then: Then::DownloadMode, started_once_restored: true });
    cuts.push(Cut { name: "with the sector of the mark written".into(), after: rest, next_is_erased: false, then: Then::DownloadMode, started_once_restored: false });
    cuts.extend((1..=CUTS_IN_THE_REST).map(|i| {
        let after = rest + (last - rest) * i / (CUTS_IN_THE_REST + 1);
        let next_is_erased = i % 2 == 1 && after < last;
        Cut { name: format!("after {} of {} other sectors{}", after - rest, last - rest, if next_is_erased { ", the next one erased" } else { "" }), after, next_is_erased, then: Then::DownloadMode, started_once_restored: i == CUTS_IN_THE_REST / 2 }
    }));
    cuts.push(Cut { name: "just before 0x4000 is erased".into(), after: last, next_is_erased: false, then: Then::DownloadMode, started_once_restored: false });
    cuts.push(Cut { name: "with 0x4000 erased and not yet written".into(), after: last + 1, next_is_erased: false, then: Then::NothingOfV016, started_once_restored: true });
    cuts
}

struct Bench { setup: Setup, another_bootloader: &'static [u8], ours_is_our_own: bool, all: [Named; 4], lived_in: Vec<u8> }

fn give_it_wheels_of_its_own(flash: &mut [u8]) {
    for (i, value) in flash[WHEELS_OF_THIS_KEYBOARD].iter_mut().enumerate() { *value = value.wrapping_add(1 + i as u8 % 5); }
}

fn not_back(home: &[u8], restored: &[u8]) -> Vec<usize> { BACK_AFTER_A_RESTORE.into_iter().flat_map(|span| changed_in(span, home, restored)).collect() }

fn curves_of_this_keyboard() -> Vec<u8> {
    let mut flash = vec![0xFF; FLASH];
    fwsc::smk_trim_fill_defaults(&mut flash);
    flash[CALIBRATION_RECORD].to_vec()
}
const OURS: usize = 0;
const STOCK: usize = 1;

struct Beginning { part: Part, cut: Option<Part>, installed: Option<Installed>, running: Option<Vec<u8>> }
struct Loss { owner: bool, foreign: bool }
struct Detour { via: usize, foreign: bool }
struct Journey { foreign: bool, from: usize, to: usize, back: bool }

impl Bench {
    fn patience(&self, seconds: u64, sectors: u64) -> u64 { seconds + self.setup.flash_times.map_or(0, |t| t.sector_us * sectors / 1_000_000) }

    fn setup_with(&self, foreign: bool) -> Setup { Setup { bootloader: Some(if foreign { self.another_bootloader } else { ALREADY_IN_THE_FLASH }), ..self.setup } }

    fn fresh(&self, which: usize) -> Result<Vec<u8>, String> { Ok(Keyboard::on(&self.all[which].package, None, Setup::default())?.flash()) }

    fn after_a_first_start_of_v016(&self) -> Result<(Vec<u8>, Part), String> {
        let mut flash = self.fresh(STOCK)?;
        flash[DATA_OF_V016].fill(0xFF);
        let started = |flash: &[u8]| {
            let mut k = Keyboard::on(&self.all[STOCK].package, Some(flash), Setup { chip: self.setup.chip, ..Setup::default() })?;
            rest(&mut k, STARTED_AFTER_MS).map(|_| k.flash())
        };
        flash = started(&flash)?;
        let mut part = Part::new("V016 starts for the first time, nothing of its own there");
        part.expect("it leaves its mark at 0xEAFF8", has(&flash, FIRST_STARTED_MARK.start, b"usrdata\0"));
        part.fact("sectors_written", sectors(changed_in(DATA_OF_V016, &vec![0xFF; FLASH], &flash)));
        flash = started(&flash)?;
        part.expect("its second start writes a calibration, the maker's curves and not this keyboard's own", flash[CALIBRATION_RECORD].ends_with(CALIBRATED) && flash[CALIBRATION_RECORD] != curves_of_this_keyboard()[..]);
        part.expect("its second start writes an address for the radio", flash[ADDRESS_AND_SUM].iter().any(|b| *b != 0xFF));
        flash[CALIBRATION_RECORD].copy_from_slice(&curves_of_this_keyboard());
        give_it_wheels_of_its_own(&mut flash);
        Ok((flash, part))
    }

    fn calibrated(&self, which: usize, foreign: bool) -> Result<Vec<u8>, String> {
        let mut flash = self.fresh(which)?;
        for span in [BOOTLOADER, KEPT_BY_EVERY_LOADER] { flash[span.clone()].copy_from_slice(&self.lived_in[span]); }
        if !foreign { return Ok(flash); }
        boot::lay_into(&mut flash, self.another_bootloader)?;
        Ok(flash)
    }

    fn sounds(&self, k: &mut Keyboard) -> Result<u32, String> {
        k.forget();
        k.key(BASS_KEY, true);
        rest(k, 300)?;
        k.key(BASS_KEY, false);
        rest(k, 100)?;
        Ok(k.loudest())
    }

    fn boots(&self, label: &str, which: usize, flash: &[u8], foreign: bool, part: &mut Part) -> Result<Vec<u8>, String> {
        let setup = self.setup_with(foreign);
        let mut k = Keyboard::on(&self.all[which].package, Some(flash), Setup { flash_times: setup.flash_times.filter(|_| which != STOCK), ..setup })?;
        guard(&mut k);
        let (note, peak) = (|| {
            started(&mut k, STARTED_AFTER_MS)?;
            let peak = self.sounds(&mut k)?;
            let note = k.heard.iter().any(|h| h.bytes.first().is_some_and(|b| b & 0xF0 == NOTE_ON));
            if which != STOCK { return Ok((note, peak)); }
            k.button(PATCH, true);
            rest(&mut k, 100)?;
            k.button(PATCH, false);
            rest(&mut k, 1000)?;
            Ok::<_, String>((note, self.sounds(&mut k)?))
        })().map_err(|why| format!("{label}: {why}"))?;
        let lit = picture::screen_rgb(&k).chunks(3).filter(|p| p.iter().any(|c| *c > 0)).count();
        part.expect(format!("{label}: the screen shows something, {lit} pixels lit"), lit > LIT_PIXELS);
        if which == STOCK { part.expect(format!("{label}: a key is a note over USB"), note); }
        hear(part, which != OURS || self.ours_is_our_own, format!("{label}: a key{}", if which == STOCK { " after PATCH" } else { "" }), peak);
        let touched: Vec<usize> = k.touched.iter().copied().filter(|at| self.ours_is_our_own || !SETTINGS_OF_MELODEES.contains(at)).collect();
        if which == OURS { part.expect(format!("{label}: its start leaves the guarded sectors alone {}", sectors(touched.clone())), touched.is_empty()); }
        Ok(k.flash())
    }

    fn stores_a_set(&self, flash: &[u8], foreign: bool, part: &mut Part) -> Result<Vec<u8>, String> {
        if !self.ours_is_our_own { part.fact("a_set_of_ours", "not our own build, none is stored"); return Ok(flash.to_vec()); }
        let mut k = Keyboard::on(&self.all[OURS].package, Some(flash), self.setup_with(foreign))?;
        started(&mut k, STARTED_AFTER_MS)?;
        k.act(Action::Enc { enc: 0, clicks: 5 });
        rest(&mut k, 500)?;
        for b in [OCTAVE_DOWN, OCTAVE_UP] { k.button(b, true); }
        rest(&mut k, 1300)?;
        for b in [OCTAVE_DOWN, OCTAVE_UP] { k.button(b, false); }
        for clicks in [20, -20] { k.act(Action::Enc { enc: 7, clicks }); rest(&mut k, 500)?; }
        k.button(OCTAVE_UP, true);
        rest(&mut k, 100)?;
        k.button(OCTAVE_UP, false);
        started(&mut k, 3000)?;
        let with_the_set = k.flash();
        let written = changed_in(0..FLASH, flash, &with_the_set);
        part.expect(format!("ours stores a set, in its own sectors only {}", sectors(written.clone())), !written.is_empty() && written.iter().all(|at| SETS_OF_OURS.contains(at)));
        Ok(with_the_set)
    }

    fn stage(&self, from: usize, flash: &[u8], to: usize, stream: &[u8], foreign: bool, part: &mut Part) -> Result<Option<(Vec<u8>, Handover)>, String> {
        let mut k = Keyboard::on(&self.all[from].package, Some(flash), self.setup_with(foreign))?;
        started(&mut k, 5000)?;
        let before = k.flash();
        guard(&mut k);
        k.writes.clear();
        let end = update::serve(&mut k, stream, self.patience(60, SECTORS_STAGED), &mut |_| {});
        let places = match (from, to) { (OURS, _) => vec![STAGED], (STOCK, OURS) => vec![SETTINGS_OF_THE_MAKER], (STOCK, _) => vec![SETTINGS_OF_THE_MAKER, STAGED_BY_V016_FOR_THEM], _ => vec![STAGED_BY_OLDER_MELODEES] };
        let outside: std::collections::BTreeSet<usize> = k.writes.iter().filter_map(|w| w.sector).filter(|at| !places.iter().any(|place| place.contains(at))).collect();
        part.writes.push((self.all[from].name, together(&k.writes)));
        part.expect(format!("staging writes nothing but the staging place {}", sectors(outside.clone())), outside.is_empty() && k.touched.is_empty());
        if let Ok(Served::Staged(at)) = end {
            let staged = k.flash();
            let image = update::loader_in(&staged, at).ok_or("the staged loader cannot be unpacked")?;
            let handover = k.hand_over(image, update::stream_end(&staged, at));
            return Ok(Some((staged, handover)));
        }
        part.fact("answer", end.err().unwrap_or_else(|| "it ends without staging a loader".into()));
        part.expect("a refusal leaves the whole flash as it was", k.flash() == before);
        rest(&mut k, 12_000)?;
        part.expect("after a refusal the keyboard still answers", !update::who(&mut k)?.is_empty());
        Ok(None)
    }

    fn loader(&self, from: &Handover, flash: &[u8]) -> Keyboard {
        Keyboard::loader(from, flash, self.setup)
    }

    fn install(&self, from: usize, flash: &[u8], to: usize, foreign: bool, part: &mut Part) -> Result<Option<Installed>, String> {
        let stream = update::as_the_updater_sends_it(&self.all[to].package);
        let Some((before, loader)) = self.stage(from, flash, to, &stream, foreign, part)? else { return Ok(None) };
        let mut k = self.loader(&loader, &before);
        guard(&mut k);
        if to == STOCK {
            rest(&mut k, LOADER_STARTED_AFTER_MS)?;
            part.expect("the maker's own loader starts and writes nothing unasked", k.flash() == before);
            part.fact("the_way_ends_here", "the maker's loader asks over USB HID, and no computer here answers that");
            return Ok(None);
        }
        let (mut steps, mut last) = (vec![], before.clone());
        let end = update::serve_the_started_loader(&mut k, &stream, self.patience(180, SECTORS_INSTALLED), &mut |k| {
            let now = &k.m.soc.flash.mem;
            let step: Vec<(usize, Vec<u8>)> = sectors_that_differ(&last, now).into_iter().map(|at| (at, now[at..at + SECTOR].to_vec())).collect();
            lay(&mut last, &step);
            if !step.is_empty() { steps.push(step); }
        });
        part.writes.push(("the loader", together(&k.writes)));
        part.expect(format!("no state on the way touches bootloader, calibration or its copy {}", sectors(k.touched.clone())), k.touched.is_empty());
        if end != Ok(Served::Finished) { return Err(format!("the loader does not finish: {end:?}")); }
        let title = format!("{} to {}, {}", self.all[from].name, self.all[to].name, bootloader(foreign));
        let done = Installed { title, to, before, steps, after: k.flash(), loader };
        done.tell_of_the_way(part);
        part.expect("the installed application is the package's", self.fresh(to)?[APPLICATION] == done.after[APPLICATION]);
        Ok(Some(done))
    }

    fn finishes_from(&self, done: &Installed, step: usize) -> bool {
        let mut k = self.loader(&done.loader, &done.state(step));
        let stream = update::as_the_updater_sends_it(&self.all[done.to].package);
        let end = update::serve_the_started_loader(&mut k, &stream, self.patience(180, SECTORS_INSTALLED), &mut |_| {});
        let now = &k.m.soc.flash.mem;
        end == Ok(Served::Finished) && now[..STAGED.start] == done.after[..STAGED.start] && now[STAGED.end..] == done.after[STAGED.end..]
    }

    fn restores(&self, home: &[u8], running: &[u8], foreign: bool, part: &mut Part) -> Result<(), String> {
        part.fact("the_restore", "the backup from 0x4000 on, only the sectors that differ: the place of the update loader, the mark erased, the rest, 0x4000 last; no restore script is played");
        let steps = restoring(home, running);
        part.fact("sectors_the_restore_writes", steps.len() - 2);
        for (line, wrong) in told_of_the_restore(home, running, running, &steps) { part.expect(format!("{line} {}", sectors(wrong.clone())), wrong.is_empty()); }
        for fault in &PLANTED {
            let (left, planted) = (fault.plant)(home, running, steps.clone());
            let named: Vec<&str> = told_of_the_restore(home, running, &left, &planted).into_iter().filter(|(_, wrong)| !wrong.is_empty()).map(|(line, _)| line).collect();
            part.expect(format!("planted: {}, is named by \"{}\" alone, named by {named:?}", fault.name, fault.named_by), named == [fault.named_by]);
        }
        part.fact("faults_planted", PLANTED.len());
        let mut restored = after_steps(running, &steps);
        for start in ["first start after the restore", "second start after the restore"] {
            restored = self.boots(start, STOCK, &restored, foreign, part)?;
            let other = not_back(home, &restored);
            part.expect(format!("{start}: bootloader, pairing, calibration, wheels, data and sounds are as before {}", sectors(other.clone())), other.is_empty());
        }
        Ok(())
    }

    fn where_it_ends(&self, flash: &[u8], bootloader: &'static [u8]) -> End {
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<End, String> {
            let mut k = Keyboard::on(&self.all[STOCK].package, Some(flash), Setup { bootloader: Some(bootloader), ..self.setup })?;
            let halted = (0..STARTED_AFTER_MS / A_LOOK_MS).find_map(|_| if k.download_mode_from_us.is_some() { None } else { rest(&mut k, A_LOOK_MS).err() });
            let answers = if halted.is_none() && k.m.soc.usb.product().is_some() && k.download_mode_from_us.is_none() { update::who(&mut k)? } else { vec![] };
            let pc = k.m.cpu.pc;
            let place = if RAM_OF_A_BOOTLOADER.contains(&pc) { "in the bootloader" } else { "outside the bootloader" };
            let told = match (halted, k.download_mode_from_us, k.m.soc.usb.product()) {
                (Some(why), _, _) => format!("{HALTS}: {why}"),
                (_, Some(at_us), _) => format!("download mode, asked for {} ms after power came, {} pixels lit", at_us / 1000, picture::screen_rgb(&k).chunks(3).filter(|p| p.iter().any(|c| *c > 0)).count()),
                (_, _, Some(name)) if !answers.is_empty() => format!("{RUNS} as \"{name}\" and answers {}", answers.join(" ")),
                (_, _, Some(name)) => format!("waits on USB as \"{name}\", {place}"),
                _ => format!("waits, silent on USB, {place}, pc {pc:#010x}, {} resets", k.m.soc.resets),
            };
            Ok(End { told, answers, opens: k.download_mode_from_us.is_some(), left: k.flash() })
        }));
        run.unwrap_or_else(|why| Err(crate::reason(why))).unwrap_or_else(|why| End { told: format!("{HALTS}: {why}"), answers: vec![], opens: false, left: flash.to_vec() })
    }

    fn cut_while_restoring(&self, home: &[u8], running: &[u8], foreign: bool) -> Part {
        let mut part = Part::new(format!("a restore cut on the way, {}", bootloader(foreign)));
        let starts_with: &'static [u8] = if foreign { self.another_bootloader } else { ALREADY_IN_THE_FLASH };
        let steps = restoring(home, running);
        let (v016, ours) = (self.where_it_ends(home, starts_with), self.where_it_ends(running, starts_with));
        part.expect(format!("the bootloader starts a whole V016: {}", v016.told), !v016.answers.is_empty());
        part.expect(format!("the bootloader starts a whole build of ours: {}", ours.told), !ours.answers.is_empty() && ours.answers != v016.answers);
        for cut in cuts_of_a_restore(&steps) {
            let half = cut.leaves(running, &steps);
            let end = self.where_it_ends(&half, starts_with);
            let name = &cut.name;
            match cut.then {
                Then::OursStarts => part.expect(format!("cut {name}, ours starts as before: {}", end.told), !ours.answers.is_empty() && end.answers == ours.answers),
                Then::DownloadMode => part.expect(format!("cut {name}, {OPENS_BY_ITSELF}: {}", end.told), end.opens),
                Then::NothingOfV016 => {}
            }
            part.expect(format!("cut {name}, nothing half restored runs: {}", end.told), end.answers.is_empty() || cut.then == Then::OursStarts);
            for (what, span) in KEPT_ON_THE_WAY {
                let lost = [unlike(&span, running, &half), unlike(&span, running, &end.left)].concat();
                part.expect(format!("cut {name}, {what} as before {}", sectors(lost.clone())), lost.is_empty() || running[span.clone()] != home[span]);
            }
            part.starts.push(json!({"cut": name, "it": end.told}));
            let again = restoring(home, &half);
            let wrong: Vec<&str> = told_of_the_restore(home, &half, home, &again).into_iter().filter(|(_, wrong)| !wrong.is_empty()).map(|(line, _)| line).collect();
            part.expect(format!("cut {name}, the restore begins again and ends whole {wrong:?}"), wrong.is_empty());
            if !cut.started_once_restored { continue; }
            let end = self.boots(&format!("V016 after a restore cut {name} and begun again"), STOCK, &after_steps(&half, &again), foreign, &mut part);
            if let Err(why) = end { part.expect(why, false); }
        }
        let old = with_0x4000_erased_first(home, running);
        for (name, after) in [("after 0x4000 is erased", 1), ("in the middle", old.len() / 2)] {
            let end = self.where_it_ends(&after_steps(running, &old[..after]), starts_with);
            if !foreign { part.expect(format!("planted: 0x4000 erased first, cut {name}, fails \"{OPENS_BY_ITSELF}\": {}", end.told), !end.opens); }
            part.starts.push(json!({"cut": format!("{name}, the order with 0x4000 erased first"), "it": end.told}));
        }
        let left = with_the_mark_left(home, running);
        let behind = left.iter().take_while(|s| STAGED.contains(&s.0)).count() + SECTORS_BEHIND_OUR_CODE;
        let end = self.where_it_ends(&after_steps(running, &left[..behind.min(left.len())]), starts_with);
        part.expect(format!("planted: the erase of the mark left out, cut after {SECTORS_BEHIND_OUR_CODE} sectors behind our code, fails \"{OPENS_BY_ITSELF}\": {}", end.told), !end.opens);
        part.starts.push(json!({"cut": "the erase of the mark left out", "it": end.told}));
        if foreign { self.cut_while_m_flasher_restores(home, running, &v016, &mut part); }
        let starts = std::mem::take(&mut part.starts);
        part.fact("starts", starts);
        part
    }

    fn cut_while_m_flasher_restores(&self, home: &[u8], running: &[u8], v016: &End, part: &mut Part) {
        let start = self.where_it_ends(running, self.another_bootloader).left;
        let steps = as_m_flasher_restores(home, &start);
        let judge = |name: String, half: Vec<u8>, part: &mut Part| {
            let end = self.where_it_ends(&half, self.another_bootloader);
            if half[BODY] == home[BODY] {
                part.expect(format!("m-flasher cut {name}, V016 starts: {}", end.told), end.answers == v016.answers);
            } else {
                part.expect(format!("m-flasher cut {name}, nothing half restored runs: {}", end.told), end.answers.is_empty());
                part.expect(format!("m-flasher cut {name}, a way in is left: {}", end.told), end.opens || end.told.contains(RECOVERY_ON_USB));
            }
            for (what, span) in KEPT_BY_M_FLASHER {
                let lost = unlike(&span, home, &end.left);
                part.expect(format!("m-flasher cut {name}, {what} as before {}", sectors(lost.clone())), lost.is_empty());
            }
            part.starts.push(json!({"cut": format!("m-flasher, {name}"), "it": end.told}));
        };
        let mut done = 0;
        for (number, run) in contiguous(&unlike(&RESTORED, home, &start)).into_iter().enumerate() {
            let length = run.len();
            let mut cuts = vec![(done + length, "erased".to_string())];
            if number == 0 {
                cuts.push((done + length + 1, "with 0x4000 written and the rest blank".into()));
                cuts.extend((1..CUTS_IN_THE_FIRST_RUN).map(|i| {
                    let written = length * i / CUTS_IN_THE_FIRST_RUN;
                    (done + length + written, format!("after {written} of {length} sectors"))
                }));
            }
            for (after, what) in cuts { judge(format!("in the run from {:#07x}, {what}", run[0]), after_steps(&start, &steps[..after]), part); }
            done += 2 * length;
        }
        let mut lost_mark = after_steps(&start, &steps.iter().take_while(|s| s.0 < CALIBRATION_COPY).cloned().collect::<Vec<_>>());
        lay(&mut lost_mark, &[erased(FIRST_STARTED.start)]);
        judge("with the whole application back and 0xEA000 blank".into(), lost_mark.clone(), part);
        lay(&mut lost_mark, &[erased(CALIBRATION_COPY)]);
        let end = self.where_it_ends(&lost_mark, self.another_bootloader);
        part.expect(format!("planted: 0xEA000 and the copy at 0xFF000 both blank, loses the calibration: {}", end.told), !unlike(&CALIBRATION_RECORD, home, &end.left).is_empty());
    }

    fn begin(&self, foreign: bool) -> Beginning {
        let mut b = Beginning { part: Part::new(format!("V016 to ours and restored, {}", bootloader(foreign))), cut: None, installed: None, running: None };
        let end = self.begun(foreign, &mut b);
        b.part.ends(end);
        b
    }

    fn begun(&self, foreign: bool, b: &mut Beginning) -> Result<(), String> {
        let before = self.calibrated(STOCK, foreign)?;
        let settled = self.boots("V016", STOCK, &before, foreign, &mut b.part)?;
        b.part.expect(format!("V016's start leaves pairing and calibration alone {}", sectors(changed_in(PAIRING_AND_CALIBRATION, &before, &settled))), settled[PAIRING_AND_CALIBRATION] == before[PAIRING_AND_CALIBRATION]);
        b.installed = self.install(STOCK, &settled, OURS, foreign, &mut b.part)?;
        let new = &b.installed.as_ref().ok_or("ours is refused")?.after;
        let running = self.boots("ours", OURS, new, foreign, &mut b.part)?;
        let running = self.stores_a_set(&running, foreign, &mut b.part)?;
        self.restores(&settled, &running, foreign, &mut b.part)?;
        b.cut = Some(self.cut_while_restoring(&settled, &running, foreign));
        b.running = Some(running);
        Ok(())
    }

    fn in_one_keyboard(&self, foreign: bool) -> Part {
        let mut part = Part::new(format!("V016 to ours in one keyboard: {} starts application, loader and application itself", bootloader(foreign)));
        let end = (|| {
            let before = self.calibrated(STOCK, foreign)?;
            let stream = update::as_the_updater_sends_it(&self.all[OURS].package);
            let mut k = Keyboard::on(&self.all[STOCK].package, Some(&before), self.setup_with(foreign))?;
            rest(&mut k, STARTED_AFTER_MS)?;
            let copy = k.flash()[COPY_SPAN].to_vec();
            if foreign { part.expect("its first start copies the calibration", copy.starts_with(b"TRIMCOPY") && copy[COPY_HEAD..] == before[CALIBRATION_RECORD]); }
            let resets = k.m.soc.resets;
            let staged = update::serve(&mut k, &stream, self.patience(60, SECTORS_STAGED), &mut |_| {})?;
            part.expect("V016 stages the loader", matches!(staged, Served::Staged(_)));
            update::answer_until_the_reset(&mut k, &stream, 30)?;
            rest(&mut k, LOADER_STARTED_AFTER_MS)?;
            part.expect("the chip is reset once", k.m.soc.resets == resets + 1);
            let installed = update::serve_the_started_loader(&mut k, &stream, self.patience(180, SECTORS_INSTALLED), &mut |_| {})?;
            part.expect("the loader that the bootloader started installs ours", installed == Served::Finished);
            started(&mut k, STARTED_AFTER_MS)?;
            part.expect(format!("the chip is reset again, {} resets", k.m.soc.resets - resets), k.m.soc.resets == resets + 2);
            let flash = k.flash();
            part.expect("the installed application is the package's", self.fresh(OURS)?[APPLICATION] == flash[APPLICATION]);
            part.expect("the bootloader, the calibration and its copy are as before", flash[BOOTLOADER] == before[BOOTLOADER] && flash[CALIBRATION_RECORD] == before[CALIBRATION_RECORD] && flash[COPY_SPAN] == copy[..]);
            part.expect("ours answers over USB", !update::who(&mut k)?.is_empty());
            let peak = self.sounds(&mut k)?;
            hear(&mut part, self.ours_is_our_own, "a key".into(), peak);
            Ok::<(), String>(())
        })();
        part.ends(end);
        part
    }

    fn without_the_mark(&self, l: &Loss) -> Part {
        let mut part = Part::new(format!("V016 without its mark, {}, {}", if l.owner { "another firmware's data there" } else { "nothing there" }, bootloader(l.foreign)));
        let end = (|| {
            let mut before = self.calibrated(STOCK, l.foreign)?;
            before[FIRST_STARTED].fill(0xFF);
            if l.owner { before[ANOTHER_OWNER.0..ANOTHER_OWNER.0 + ANOTHER_OWNER.1.len()].copy_from_slice(ANOTHER_OWNER.1); }
            let once = self.boots("first start", STOCK, &before, l.foreign, &mut part)?;
            let erased = |flash: &[u8], span: Span| flash[span].iter().all(|b| *b == 0xFF);
            let kept = once[CALIBRATION_RECORD] == before[CALIBRATION_RECORD];
            part.fact("calibration_after_the_first_start", if kept { "kept" } else if erased(&once, CALIBRATION_RECORD) { "erased" } else { "replaced" });
            part.fact("pairing_after_the_first_start", if erased(&once, ADDRESS_AND_SUM) { "erased" } else { "kept" });
            part.fact("sectors_erased_or_changed", sectors(changed_in(DATA_OF_V016, &before, &once)));
            part.fact("whole_block_empty", erased(&once, ERASED_WITHOUT_THE_MARK));
            let twice = self.boots("second start", STOCK, &once, l.foreign, &mut part)?;
            if l.foreign { part.expect("another bootloader has brought the calibration back by the second start", twice[CALIBRATION_RECORD] == before[CALIBRATION_RECORD]); }
            Ok::<(), String>(())
        })();
        part.ends(end);
        part
    }

    fn detour(&self, d: &Detour) -> (Part, Vec<Installed>) {
        let via = self.all[d.via].name;
        let mut part = Part::new(format!("V016 to {via} to ours and restored, {}", bootloader(d.foreign)));
        let mut all = vec![];
        let end = (|| {
            let before = self.calibrated(STOCK, d.foreign)?;
            let home = self.boots("V016", STOCK, &before, d.foreign, &mut part)?;
            let there = self.install(STOCK, &home, d.via, d.foreign, &mut part)?.ok_or(format!("V016 refuses {via}"))?;
            let visited = self.boots(via, d.via, &there.after, d.foreign, &mut part)?;
            all.push(there);
            let ours = self.install(d.via, &visited, OURS, d.foreign, &mut part)?.ok_or(format!("{via} refuses ours"))?;
            let running = self.boots("ours", OURS, &ours.after, d.foreign, &mut part)?;
            let running = self.stores_a_set(&running, d.foreign, &mut part)?;
            all.push(ours);
            part.fact("data_of_v016_changed_on_the_way", sectors(changed_in(DATA_OF_V016, &home, &running)));
            part.expect("pairing and calibration come through the whole way", running[PAIRING_AND_CALIBRATION] == home[PAIRING_AND_CALIBRATION]);

            let mut program_only = running.clone();
            program_only[PROGRAM_AND_SETTINGS].copy_from_slice(&home[PROGRAM_AND_SETTINGS]);
            let mut without_a_restore = Part::new("");
            match self.boots("V016 without a restore", STOCK, &program_only, d.foreign, &mut without_a_restore) {
                Ok(after) => {
                    part.fact("without_a_restore_it_lives", without_a_restore.right());
                    part.fact("without_a_restore_calibration_kept", after[CALIBRATION_RECORD] == home[CALIBRATION_RECORD]);
                    part.fact("without_a_restore_other_data", sectors(changed_in(DATA_OF_V016, &home, &after)));
                }
                Err(why) => part.fact("without_a_restore", why),
            }

            self.restores(&home, &running, d.foreign, &mut part)?;
            Ok::<(), String>(())
        })();
        part.ends(end);
        (part, all)
    }

    fn travel(&self, j: &Journey, ours_running: Option<&[u8]>) -> (Part, Vec<Installed>) {
        let mut part = Part::new(format!("{} to {}{}, {}", self.all[j.from].name, self.all[j.to].name, if j.back { " and back" } else { "" }, bootloader(j.foreign)));
        let mut all = vec![];
        let end = (|| {
            let flash = match ours_running { Some(flash) if j.from == OURS => flash.to_vec(), _ => self.calibrated(j.from, j.foreign)? };
            let there = self.install(j.from, &flash, j.to, j.foreign, &mut part)?;
            if j.from == OURS && j.to == STOCK && j.foreign { part.expect("V016 is refused, for it would replace the bootloader", there.is_none()); }
            part.fact("installed", there.is_some());
            let arrived = match &there { Some(done) => Some(self.boots(&format!("{} after {}", self.all[j.to].name, self.all[j.from].name), j.to, &done.after, j.foreign, &mut part)?), None => None };
            all.extend(there);
            if !j.back { return Ok(()); }
            let start = match arrived { Some(flash) => flash, None => self.calibrated(j.to, j.foreign)? };
            let back = self.install(j.to, &start, j.from, j.foreign, &mut part)?;
            part.expect(format!("{} installs from {}", self.all[j.from].name, self.all[j.to].name), back.is_some());
            if let Some(done) = &back { self.boots(&format!("{} after {}", self.all[j.from].name, self.all[j.to].name), j.from, &done.after, j.foreign, &mut part)?; }
            all.extend(back);
            Ok::<(), String>(())
        })();
        part.ends(end);
        (part, all)
    }

    fn cut(&self, all: &[Installed], cuts: Cuts, players: usize) -> Vec<Part> {
        let wanted = |done: &Installed| !matches!(cuts, Cuts::OnTheWayToOurs { .. }) || done.title.starts_with("V016 to ours");
        let places: Vec<(usize, usize)> = all.iter().enumerate().filter(|(_, done)| wanted(done)).flat_map(|(i, done)| cuts.among(done.steps.len()).into_iter().map(move |step| (i, step))).collect();
        let ends = crew::each(players, &places, |&(i, step)| self.finishes_from(&all[i], step));
        all.iter().enumerate().filter(|(_, done)| wanted(done)).map(|(i, done)| {
            let mut part = Part::new(format!("power cuts, {}", done.title));
            let mine: Vec<(usize, bool)> = places.iter().zip(&ends).filter(|(p, _)| p.0 == i).map(|(p, end)| (p.1, matches!(end, Ok(true)))).collect();
            part.fact("cut_after_states", mine.iter().map(|m| m.0).collect::<Vec<_>>());
            let unfinished: Vec<usize> = mine.iter().filter(|m| !m.1).map(|m| m.0).collect();
            part.expect(format!("cut at {} places, the same loader finishes the same installation, but not after {unfinished:?}", mine.len()), unfinished.is_empty());
            part
        }).collect()
    }
}

fn bootloader(foreign: bool) -> &'static str { if foreign { "another bootloader" } else { "the maker's bootloader" } }

fn failed<T>(title: &str, why: String, rest: T) -> (Part, T) {
    let mut part = Part::new(title);
    part.expect(why, false);
    (part, rest)
}

fn installs(order: &Order, folder: &str) -> Result<Vec<Part>, String> {
    if folder != KEPT_HERE && !Path::new(folder).is_dir() { return Err(format!("{folder} is not a folder; --against {KEPT_HERE} takes the tool's own copies")); }
    let kept = |name, original: &Original| Ok::<_, String>(Named { name, package: package_from(folder, original)? });
    let another_bootloader = match order.setup.bootloader { Some(given) => given, None => bootloader_from(KEPT_HERE)?.leak() };
    let mut bench = Bench { another_bootloader, ours_is_our_own: !order.build.symbols.is_empty(), setup: Setup { chip: Some(CHIP_EVERY_FIRMWARE_KNOWS), ..order.setup }, lived_in: vec![], all: [Named { name: "ours", package: order.build.package.clone() }, kept("V016", &V016)?, kept("SMK-dee", &DEE)?, kept("Melodee", &MELODEE)?] };
    for (which, named) in bench.all.iter().enumerate() { bench.fresh(which).map_err(|why| format!("{}: {why}", named.name))?; }
    let (lived_in, first) = bench.after_a_first_start_of_v016()?;
    bench.lived_in = lived_in;
    let losses: Vec<Loss> = [false, true].into_iter().flat_map(|foreign| [false, true].map(|owner| Loss { owner, foreign })).collect();
    let lost = crew::each(order.players, &losses, |l| bench.without_the_mark(l));
    let begun: Vec<Beginning> = crew::each(order.players, &[false, true], |foreign| bench.begin(*foreign)).into_iter().map(|b| b.unwrap_or_else(|why| {
        let (part, _) = failed("V016 to ours", why, ());
        Beginning { part, cut: None, installed: None, running: None }
    })).collect();
    let journeys: Vec<Journey> = [false, true].into_iter().flat_map(|foreign| {
        let others = STOCK + 1..bench.all.len();
        std::iter::once(Journey { foreign, from: OURS, to: STOCK, back: false })
            .chain(others.clone().map(move |to| Journey { foreign, from: OURS, to, back: true }))
            .chain(others.map(move |from| Journey { foreign, from, to: STOCK, back: false }))
    }).collect();
    let travelled = crew::each(order.players, &journeys, |j| bench.travel(j, begun[j.foreign as usize].running.as_deref()));
    let mut parts: Vec<Part> = std::iter::once(first).chain(lost.into_iter().map(|p| p.unwrap_or_else(|why| failed("V016 without its mark", why, ()).0))).collect();
    let mut all = vec![];
    let detours: Vec<Detour> = [false, true].into_iter().flat_map(|foreign| (STOCK + 1..bench.all.len()).map(move |via| Detour { via, foreign })).collect();
    let detoured = crew::each(order.players, &detours, |d| bench.detour(d));
    for b in begun {
        parts.push(b.part);
        parts.extend(b.cut);
        all.extend(b.installed);
    }
    parts.extend(crew::each(order.players, &[false, true], |foreign| bench.in_one_keyboard(*foreign)).into_iter().map(|p| p.unwrap_or_else(|why| failed("V016 to ours in one keyboard", why, ()).0)));
    for t in travelled.into_iter().chain(detoured) {
        let (part, done) = t.unwrap_or_else(|why| failed("an installation", why, vec![]));
        parts.push(part);
        all.extend(done);
    }
    parts.extend(bench.cut(&all, order.cuts, order.players));
    Ok(parts)
}

pub fn run(order: &Order, k: &mut Keyboard) -> Result<(bool, String, Value), String> {
    let (mut right, mut text, session) = ordinary_session(k, !order.build.symbols.is_empty());
    let mut parts = vec![session];
    if let Some(folder) = order.against {
        for part in installs(order, folder)? {
            right &= part.right();
            text += &part.as_text();
            parts.push(part.as_json());
        }
    }
    Ok((right, text, json!({"build": order.build.name, "right": right, "parts": parts})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_planted_fault_of_the_way_back_is_named_by_its_own_line_alone() {
        let mut home: Vec<u8> = (0..FLASH).map(|i| (i % 251) as u8).collect();
        give_it_wheels_of_its_own(&mut home);
        let mut running = home.clone();
        for b in &mut running[BODY] { *b ^= 0x11; }
        running[SETS_OF_OURS].fill(7);
        running[STAGED].fill(3);
        let steps = restoring(&home, &running);
        assert_eq!(steps.len(), 2 + (BODY.len() + SETS_OF_OURS.len() + STAGED.len()) / SECTOR);
        for cut in cuts_of_a_restore(&steps) {
            let half = cut.leaves(&running, &steps);
            assert_eq!(half[RESTORED.start..][..SECTOR] == running[RESTORED.start..][..SECTOR], cut.then != Then::NothingOfV016, "{}", cut.name);
            assert_eq!(half[COMMIT] == running[COMMIT], cut.then == Then::OursStarts, "{}", cut.name);
            let again = restoring(&home, &half);
            assert!(told_of_the_restore(&home, &half, &home, &again).iter().all(|(_, wrong)| wrong.is_empty()), "{}", cut.name);
        }
        let mut with_v016_first = running.clone();
        with_v016_first[RESTORED.start..][..SECTOR].copy_from_slice(&home[RESTORED.start..][..SECTOR]);
        assert!(restoring(&home, &with_v016_first)[0] == erased(RESTORED.start));
        assert!(restoring(&home, &home).is_empty());
        assert!(told_of_the_restore(&home, &running, &running, &steps).iter().all(|(_, wrong)| wrong.is_empty()));
        for fault in &PLANTED {
            let (left, planted) = (fault.plant)(&home, &running, steps.clone());
            let named: Vec<&str> = told_of_the_restore(&home, &running, &left, &planted).into_iter().filter(|(_, wrong)| !wrong.is_empty()).map(|(line, _)| line).collect();
            assert_eq!(named, [fault.named_by], "{}", fault.name);
        }
    }

    #[test]
    fn a_restore_without_the_wheels_of_this_keyboard_is_seen() {
        let of_v016 = vec![9; FLASH];
        let mut home = of_v016.clone();
        give_it_wheels_of_its_own(&mut home);
        assert!(not_back(&home, &home).is_empty());
        let mut restored = home.clone();
        restored[WHEELS_OF_THIS_KEYBOARD].copy_from_slice(&of_v016[WHEELS_OF_THIS_KEYBOARD]);
        assert_eq!(not_back(&home, &restored), [0xC2000]);
    }

    #[test]
    fn cuts_are_spread_over_the_way() {
        assert_eq!(Cuts::read(None).unwrap().among(80), [10, 20, 30, 40, 50, 60, 70]);
        assert_eq!(Cuts::read(Some("all")).unwrap().among(3), [0, 1, 2]);
        assert!(Cuts::read(Some("0")).unwrap().among(9).is_empty() && Cuts::Places(5).among(0).is_empty() && Cuts::read(Some("some")).is_err());
        assert_eq!(Cuts::read(Some("ours:1/4")).unwrap().among(10), [1, 5, 9]);
        assert!(Cuts::read(Some("ours:4/4")).is_err() && Cuts::read(Some("ours:x")).is_err());
    }

    #[test]
    fn a_state_is_the_flash_with_every_step_before_it() {
        let step = |at: usize, b: u8| vec![(at, vec![b; SECTOR])];
        let done = Installed { title: String::new(), to: 0, before: vec![0; 2 * SECTOR], steps: vec![step(0, 1), step(SECTOR, 2), step(0, 3)], after: vec![], loader: Handover { image: vec![], kept: vec![], stream_end: 0 } };
        let ends = |flash: Vec<u8>| (flash[0], flash[SECTOR]);
        assert_eq!((ends(done.state(0)), ends(done.state(1)), ends(done.state(2))), ((1, 0), (1, 2), (3, 2)));
    }

    #[test]
    fn writes_to_one_sector_are_told_once() {
        let write = |at_us, sector| Write { at_us, sector, operations: 1 };
        let told = together(&[write(1, Some(0x9D000)), write(5, Some(0x9D000)), write(9, None)]);
        assert_eq!((told.len(), &told[0]["sector"], &told[0]["to_us"], &told[0]["operations"]), (2, &json!("0x9d000"), &json!(5), &json!(2)));
    }
}
