use crate::builds::{self, Build};
use crate::crew;
use crate::keyboard::{CHIP_EVERY_FIRMWARE_KNOWS, Handover, Keyboard, Setup, Write, PATCH};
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
const PAIRING_AND_CALIBRATION: Span = 0xC0000..0xC2000;
const ERASED_WITHOUT_THE_MARK: Span = 0xC0000..0xD0000;
const DATA_OF_V016: Span = 0xC0000..0xEB000;
const KEPT_BY_EVERY_LOADER: Span = 0xC0000..FLASH;
const SETTINGS_OF_THE_MAKER: Span = 0x9D000..0xC0000;
const ANOTHER_OWNER: (usize, &[u8]) = (0xC2000, b"FELU");
const TRIM_MARK: (usize, &[u8]) = (0x224, b"trimdat\0");
const COPY_HEAD: usize = 16;
const COPY_SPAN: Span = CALIBRATION_COPY..CALIBRATION_COPY + COPY_HEAD + 0x22C;
const A_POINT_OF_THIS_KEYBOARD: usize = 0xC100A;
const APPLICATION: Span = 0x4000..0x93000;
const BODY: Span = 0x4000..0x9D000;
const COMMIT: Span = 0x91000..0x92000;
const STAGED: Span = 0xBB000..0xC0000;
const IN_ANOTHER_BOOTLOADER: Span = 0x3F00..0x3F20;
const KEYBOARD_NUMBER: usize = 0xC0000;
const HEARD_ABOVE: u32 = 200;
const LIT_PIXELS: usize = 1000;
const NOTE_ON: u8 = 0x90;
const BASS_KEY: u8 = 20;
const DRUM_KEY: u8 = 0;
const STARTED_AFTER_MS: u64 = 6000;
const SECTORS_STAGED: u64 = 8;
const SECTORS_INSTALLED: u64 = 200;

const ORIGINALS: &str = "https://raw.githubusercontent.com/djStrombo/SMK-dee/5f80fcefe4c58ade53e73285eda30f4cacdf9af1/web/firmware";
const SECONDS_TO_FETCH: &str = "900";
pub const KEPT_HERE: &str = "shelf";
struct Original { file: &'static str, there: &'static str, sum: &'static str }
const V016: Original = Original { file: "stock-016.fwsc", there: "SMK-37_Elite_016.fwsc", sum: "b2ee38abfef3ae922e4eecdb8a551e14345300ae6f270265feacd33b6ef99cb6" };
const DEE: Original = Original { file: "smk-dee.fwsc", there: "smk-dee-elite.fwsc", sum: "2682685bb86919c9b585394134027d681e85eebe719864a0697274593e76d973" };
const MELODEE: Original = Original { file: "melodee.fwsc", there: "melodee-smk37-elite-v1.3.2.fwsc", sum: "4382c67a25cbe40a24bf8df41fa11413a74789ab8c3119114723d296493a49b9" };

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cuts { Places(usize), Everywhere }

impl Cuts {
    pub fn read(text: Option<&str>) -> Result<Cuts, String> {
        match text {
            None => Ok(Cuts::Places(7)),
            Some("all") => Ok(Cuts::Everywhere),
            Some(n) => n.parse().map(Cuts::Places).map_err(|_| format!("--cuts {n} is neither a number nor all")),
        }
    }
    fn among(self, states: usize) -> Vec<usize> {
        match self {
            Cuts::Everywhere => (0..states).collect(),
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
struct Part { title: String, facts: Vec<(&'static str, Value)>, checks: Vec<(String, bool)>, writes: Vec<(&'static str, Vec<Value>)> }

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

fn guard(k: &mut Keyboard) { for span in GUARDED { k.guard(span.start, span.end); } }

fn sectors(touched: impl IntoIterator<Item = usize>) -> Value { json!(touched.into_iter().map(|at| format!("{at:#07x}")).collect::<Vec<_>>()) }

fn changed_in(span: Span, a: &[u8], b: &[u8]) -> Vec<usize> { sectors_that_differ(&a[span.clone()], &b[span.clone()]).into_iter().map(|at| at + span.start).collect() }

fn sectors_that_differ(a: &[u8], b: &[u8]) -> Vec<usize> { (0..a.len().min(b.len())).step_by(SECTOR).filter(|&at| a[at..at + SECTOR] != b[at..at + SECTOR]).collect() }

fn hear(part: &mut Part, demanded: bool, what: String, peak: u32) {
    if demanded { part.expect(format!("{what} sounds, peak {peak}"), peak > HEARD_ABOVE); }
    else if peak <= HEARD_ABOVE { part.expect(format!("{what} is silent, which only our own build must not be"), true); }
}

pub fn ordinary_session(k: &mut Keyboard, ours: bool) -> (bool, String, Value) {
    let mut part = Part::new("an ordinary session");
    for span in GUARDED.into_iter().filter(|s| ours || *s != FIRST_STARTED) { k.guard(span.start, span.end); }
    let end = (|| {
        rest(k, STARTED_AFTER_MS)?;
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
    let address = format!("{ORIGINALS}/{}", original.there);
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
            half_with_mark += (now[COMMIT].iter().any(|b| *b != 0xFF) && now[BODY] != self.before[BODY] && now[BODY] != self.after[BODY]) as usize;
        }
        part.fact("states_on_the_way", self.steps.len());
        part.fact("without_the_staged_loader", without_loader);
        part.fact("half_written_with_a_mark", half_with_mark);
    }
}

fn has(flash: &[u8], at: usize, what: &[u8]) -> bool { flash[at..at + what.len()] == *what }

fn another_bootloader_starts(flash: &[u8]) -> Vec<u8> {
    let mut flash = flash.to_vec();
    let record = |flash: &[u8]| flash[CALIBRATION_RECORD].to_vec();
    let head = |record: &[u8]| [&b"TRIMCOPY"[..], &(CALIBRATION_RECORD.start as u32).to_le_bytes(), &(record.len() as u16).to_le_bytes(), &fwsc::crc16(record).to_le_bytes()].concat();
    let copied = flash[COPY_SPAN][COPY_HEAD..].to_vec();
    let copy_is_whole = flash[COPY_SPAN][..COPY_HEAD] == head(&copied)[..] && has(&copied, TRIM_MARK.0, TRIM_MARK.1);
    let calibrated = has(&flash, CALIBRATION_RECORD.start + TRIM_MARK.0, TRIM_MARK.1);
    if !calibrated && copy_is_whole {
        flash[CALIBRATION_RECORD.start..CALIBRATION_RECORD.start + SECTOR].fill(0xFF);
        flash[CALIBRATION_RECORD].copy_from_slice(&copied);
    } else if calibrated && flash[COPY_SPAN].iter().all(|b| *b == 0xFF) {
        let kept = record(&flash);
        flash[COPY_SPAN].copy_from_slice(&[head(&kept), kept].concat());
    }
    flash
}

struct Bench { setup: Setup, all: [Named; 4], lived_in: Vec<u8> }
const OURS: usize = 0;
const STOCK: usize = 1;

struct Beginning { part: Part, installed: Option<Installed>, running: Option<Vec<u8>> }
struct Loss { owner: bool, foreign: bool }
struct Journey { foreign: bool, from: usize, to: usize, back: bool }

impl Bench {
    fn patience(&self, seconds: u64, sectors: u64) -> u64 { seconds + self.setup.flash_times.map_or(0, |t| t.sector_us * sectors / 1_000_000) }

    fn fresh(&self, which: usize) -> Result<Vec<u8>, String> { Ok(Keyboard::on(&self.all[which].package, None, Setup::default())?.flash()) }

    fn after_a_first_start_of_v016(&self) -> Result<Vec<u8>, String> {
        let mut flash = self.fresh(STOCK)?;
        flash[DATA_OF_V016].fill(0xFF);
        let mut k = Keyboard::on(&self.all[STOCK].package, Some(&flash), Setup { chip: self.setup.chip, ..Setup::default() })?;
        rest(&mut k, STARTED_AFTER_MS)?;
        let mut flash = k.flash();
        if !has(&flash, FIRST_STARTED_MARK.start, b"usrdata\0") { return Err("V016's first start leaves no mark at 0xEAFF8".into()); }
        fwsc::smk_trim_fill_defaults(&mut flash);
        flash[A_POINT_OF_THIS_KEYBOARD] += 1;
        for i in 0..10 { flash[KEYBOARD_NUMBER + i] = 0x31 + i as u8; }
        Ok(flash)
    }

    fn calibrated(&self, which: usize, foreign: bool) -> Result<Vec<u8>, String> {
        let mut flash = self.fresh(which)?;
        flash[KEPT_BY_EVERY_LOADER].copy_from_slice(&self.lived_in[KEPT_BY_EVERY_LOADER]);
        if !foreign { return Ok(flash); }
        for b in &mut flash[IN_ANOTHER_BOOTLOADER] { *b ^= 0x5A; }
        Ok(another_bootloader_starts(&flash))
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
        let begins = if foreign { another_bootloader_starts(flash) } else { flash.to_vec() };
        let mut k = Keyboard::on(&self.all[which].package, Some(&begins), self.setup)?;
        guard(&mut k);
        let (note, peak) = (|| {
            rest(&mut k, STARTED_AFTER_MS)?;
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
        part.expect(format!("{label}: a key sounds{}, peak {peak}", if which == STOCK { " after PATCH" } else { "" }), peak > HEARD_ABOVE);
        if which == OURS { part.expect(format!("{label}: its start leaves the guarded sectors alone {}", sectors(k.touched.clone())), k.touched.is_empty()); }
        Ok(k.flash())
    }

    fn stage(&self, from: usize, flash: &[u8], stream: &[u8], part: &mut Part) -> Result<Option<(Vec<u8>, Handover)>, String> {
        let mut k = Keyboard::on(&self.all[from].package, Some(flash), self.setup)?;
        rest(&mut k, 5000)?;
        let started = k.flash();
        guard(&mut k);
        k.writes.clear();
        let end = update::serve(&mut k, stream, self.patience(60, SECTORS_STAGED), &mut |_| {});
        let place = if from == OURS { STAGED } else { SETTINGS_OF_THE_MAKER };
        let outside: std::collections::BTreeSet<usize> = k.writes.iter().filter_map(|w| w.sector).filter(|at| !place.contains(at)).collect();
        part.writes.push((self.all[from].name, together(&k.writes)));
        part.expect(format!("staging writes nothing but the staging place {}", sectors(outside.clone())), outside.is_empty() && k.touched.is_empty());
        if let Ok(Served::Staged(at)) = end {
            let staged = k.flash();
            let image = update::loader_in(&staged, at).ok_or("the staged loader cannot be unpacked")?;
            let handover = k.hand_over(image, update::stream_end(&staged, at));
            return Ok(Some((staged, handover)));
        }
        part.fact("answer", end.err().unwrap_or_else(|| "it ends without staging a loader".into()));
        part.expect("a refusal leaves the whole flash as it was", k.flash() == started);
        rest(&mut k, 12_000)?;
        part.expect("after a refusal the keyboard still answers", !update::who(&mut k)?.is_empty());
        Ok(None)
    }

    fn loader(&self, from: &Handover, flash: &[u8]) -> Keyboard {
        Keyboard::loader(from, flash, self.setup)
    }

    fn install(&self, from: usize, flash: &[u8], to: usize, foreign: bool, part: &mut Part) -> Result<Option<Installed>, String> {
        let stream = update::as_the_updater_sends_it(&self.all[to].package);
        let Some((before, loader)) = self.stage(from, flash, &stream, part)? else { return Ok(None) };
        let mut k = self.loader(&loader, &before);
        guard(&mut k);
        let (mut steps, mut last) = (vec![], before.clone());
        let end = update::serve(&mut k, &stream, self.patience(180, SECTORS_INSTALLED), &mut |k| {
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
        let end = update::serve(&mut k, &stream, self.patience(180, SECTORS_INSTALLED), &mut |_| {});
        let now = &k.m.soc.flash.mem;
        end == Ok(Served::Finished) && now[..STAGED.start] == done.after[..STAGED.start] && now[STAGED.end..] == done.after[STAGED.end..]
    }

    fn begin(&self, foreign: bool) -> Beginning {
        let mut b = Beginning { part: Part::new(format!("V016 to ours and restored, {}", bootloader(foreign))), installed: None, running: None };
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
        let mut restored = settled.clone();
        restored[BOOTLOADER].copy_from_slice(&running[BOOTLOADER]);
        let after = self.boots("V016 restored in download mode", STOCK, &restored, foreign, &mut b.part)?;
        b.part.expect("the restore keeps the bootloader and brings the calibration back", after[BOOTLOADER] == running[BOOTLOADER] && after[CALIBRATION_RECORD] == settled[CALIBRATION_RECORD]);
        b.running = Some(running);
        Ok(())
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
            part.fact("calibration", if kept { "kept" } else if erased(&once, CALIBRATION_RECORD) { "erased" } else { "replaced" });
            part.fact("pairing", if erased(&once, KEYBOARD_NUMBER..KEYBOARD_NUMBER + 10) { "erased" } else { "kept" });
            part.fact("sectors_erased_or_changed", sectors(changed_in(DATA_OF_V016, &before, &once)));
            part.fact("whole_block_empty", erased(&once, ERASED_WITHOUT_THE_MARK));
            let twice = self.boots("second start", STOCK, &once, l.foreign, &mut part)?;
            if l.foreign { part.expect("another bootloader has brought the calibration back by the second start", twice[CALIBRATION_RECORD] == before[CALIBRATION_RECORD]); }
            Ok::<(), String>(())
        })();
        part.ends(end);
        part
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
        let places: Vec<(usize, usize)> = all.iter().enumerate().flat_map(|(i, done)| cuts.among(done.steps.len()).into_iter().map(move |step| (i, step))).collect();
        let ends = crew::each(players, &places, |&(i, step)| self.finishes_from(&all[i], step));
        all.iter().enumerate().map(|(i, done)| {
            let mut part = Part::new(format!("power cuts, {}", done.title));
            let mine: Vec<(usize, bool)> = places.iter().zip(&ends).filter(|(p, _)| p.0 == i).map(|(p, end)| (p.1, matches!(end, Ok(true)))).collect();
            part.fact("cut_after_states", mine.iter().map(|m| m.0).collect::<Vec<_>>());
            let unfinished: Vec<usize> = mine.iter().filter(|m| !m.1).map(|m| m.0).collect();
            part.expect(format!("cut at {} places, the same loader finishes the same installation, but not after {unfinished:?}", mine.len()), unfinished.is_empty());
            part
        }).collect()
    }
}

fn bootloader(foreign: bool) -> &'static str { if foreign { "another bootloader (its calibration guard rebuilt)" } else { "the maker's bootloader" } }

fn failed<T>(title: &str, why: String, rest: T) -> (Part, T) {
    let mut part = Part::new(title);
    part.expect(why, false);
    (part, rest)
}

fn installs(order: &Order, folder: &str) -> Result<Vec<Part>, String> {
    if folder != KEPT_HERE && !Path::new(folder).is_dir() { return Err(format!("{folder} is not a folder; --against {KEPT_HERE} takes the tool's own copies")); }
    let kept = |name, original: &Original| Ok::<_, String>(Named { name, package: package_from(folder, original)? });
    let mut bench = Bench { setup: Setup { chip: Some(CHIP_EVERY_FIRMWARE_KNOWS), ..order.setup }, lived_in: vec![], all: [Named { name: "ours", package: order.build.package.clone() }, kept("V016", &V016)?, kept("SMK-dee", &DEE)?, kept("Melodee", &MELODEE)?] };
    for (which, named) in bench.all.iter().enumerate() { bench.fresh(which).map_err(|why| format!("{}: {why}", named.name))?; }
    bench.lived_in = bench.after_a_first_start_of_v016()?;
    let losses: Vec<Loss> = [false, true].into_iter().flat_map(|foreign| [false, true].map(|owner| Loss { owner, foreign })).collect();
    let lost = crew::each(order.players, &losses, |l| bench.without_the_mark(l));
    let begun: Vec<Beginning> = crew::each(order.players, &[false, true], |foreign| bench.begin(*foreign)).into_iter().map(|b| b.unwrap_or_else(|why| {
        let (part, _) = failed("V016 to ours", why, ());
        Beginning { part, installed: None, running: None }
    })).collect();
    let journeys: Vec<Journey> = [false, true].into_iter().flat_map(|foreign| {
        let others = STOCK + 1..bench.all.len();
        std::iter::once(Journey { foreign, from: OURS, to: STOCK, back: false })
            .chain(others.clone().map(move |to| Journey { foreign, from: OURS, to, back: true }))
            .chain(others.map(move |from| Journey { foreign, from, to: STOCK, back: false }))
    }).collect();
    let travelled = crew::each(order.players, &journeys, |j| bench.travel(j, begun[j.foreign as usize].running.as_deref()));
    let mut parts: Vec<Part> = lost.into_iter().map(|p| p.unwrap_or_else(|why| failed("V016 without its mark", why, ()).0)).collect();
    let mut all = vec![];
    for b in begun {
        parts.push(b.part);
        all.extend(b.installed);
    }
    for t in travelled {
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
    fn cuts_are_spread_over_the_way() {
        assert_eq!(Cuts::read(None).unwrap().among(80), [10, 20, 30, 40, 50, 60, 70]);
        assert_eq!(Cuts::read(Some("all")).unwrap().among(3), [0, 1, 2]);
        assert!(Cuts::read(Some("0")).unwrap().among(9).is_empty() && Cuts::Places(5).among(0).is_empty() && Cuts::read(Some("some")).is_err());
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
