use fm1_soc::reality::Reality;
use fm1_soc::spiflash::FlashTimes;
use serde_json::{json, Value};
use smk37_live::builds::{self, Build};
use smk37_live::examine::{Examination, Wishes};
use smk37_live::keyboard::{flash_with_modules, Keyboard, Setup};
use smk37_live::partner::{Partner, StandIn};
use smk37_live::glass::Reader;
use smk37_live::real_partner::{Poor, RealPartner};
use smk37_live::agreement::Told;
use smk37_live::right_of_way::Playing;
use smk37_live::session::Session;
use smk37_live::truths::Plant;
use smk37_live::faults::Fault;
use smk37_live::{cases, chip, compare, delay, flash, load, meet, play, random, right_of_way, steps, time};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;

const HELP: &str = "smk37 [firmware] <verb> [...]

firmware: a .fwsc file, a folder with package.fwsc, or the number of a run; without it the newest build kept here, fetched if there is none

  play                 play it here: computer keys, mouse, MIDI keyboard, sound card
      --mc420 host:port    linked to an MC-420 (its token in LAB_TOKEN)
      --midi name          only this MIDI input    --silent   no sound    --seconds n
  run <case>...        play cases: parts of names, name[setup], all, ready, or a .case file
      --share n/of         one share of them       --players n
      --mc420 host:port    against a real MC-420 or its program, one after another, in real time
      --between command    done before every case, to start that program anew
      --restart command    what the line mc restarts does; --loss share for a poor link,
      --stalls share       of packets after which nothing gets through for up to 150 ms
      --plant still|all    play every right case again with each control it works held still; all: also exchanged with
                           its neighbour, and its release swallowed; says by what the fault was caught, or missed
      --fault \"still K4\"   play with this one fault: still, exchange K4 K5, swallow L1
      --skip a,b           not the cases with these parts in their names
      --keep-times file    the seconds of every run; --by-times file shares them out so that all shares end alike
      --keep-prints file   the measures of every recording; --given-prints file tells what sounds otherwise than there
  random               play it like a musician and find what breaks it, --seed n --runs n --seconds n --minutes n
      --setup S,K,M,A      alone, with the KO's clock, linked to the stand-in for the MC-420, both; one after another
      --map file           the instrument's map.tsv, so that every row of it is played; found by itself beside the cases
      --steps file         play these steps once more and judge them the same way    --limit us   no block longer
      --glass program      this program of the instrument reads every picture and says what contradicts it
      --plant 'writes PAD3'  plant a fault: a check and the control that starts it, or still K4, exchange K4 K5, swallow U1
  random prove         plant one fault for every check and see that each is found and made short
      --prove-only a,b     only these checks; empty for all
  cases                list them
  shot [steps]         a picture of screen and pads after the steps, or --at ms
  listen <steps>       play steps and record; again what play recorded
      --read symbol:bytes  memory of the firmware at the end, also after shot
      --usb-audio          also what a computer records over USB: usb-audio.wav, empty packets
  load [names]         time of every part of the sound, missed blocks, the longest block on each core;
                       wrong above half a block, or --limit us
  link --mc420 a:p     link to an MC-420 and count the traffic, --seconds n
  probe                call it over Bluetooth from a stand-in and play
  fetch                get the newest build
  flash                every write to the flash in an ordinary session, and that the guarded sectors stay
      --against folder     install from and to V016, SMK-dee and Melodee (stock-016.fwsc, smk-dee.fwsc, melodee.fwsc there,
                           fetched if missing; the word shelf takes the tool's own copies), power cuts on the way
      --cuts n             places to cut the power in every installation, 7, or all for every state of the flash,
                           or ours:0/4 for the first of four shares of every state on the way from V016 to ours
  delay                from a key's second contact to sound at the output, --limit ms, 6
  time <image> <symbols> [function arguments...]    a flat image's functions on the cost model
      --script file        jobs of calls instead of one function, see docs/TIME.md    --times n
      --listing file       time and count of every instruction of the first job, beside --disassembly file
      --read symbol:bytes  --floats symbol:n    --limit us
  compare <a> <b> [steps]  two packages with the same steps, two sounds, two pictures or two folders of them
      --within dB          the difference in sound may be this far below the first

  --check              stop at whatever a real chip would not do: memory never written, writes outside an object or into code,
                       stacks past their end; also races, lost and late interrupts, functions that ran; about twenty times slower
      --go-on              list everything instead of stopping at the first
      --from ms            begin the checks only then: the start goes by fast, and all memory counts as written
      --uneven seed        every turn has another length, up to --turn
  --turn n             core 1 gets its share after every n instructions of core 0: 1024, with --check 32; 1 is the finest
  --faults seed        power cuts, radio loss, bounce, noise, slow and failing flash in the first --seconds n, 60

  --limited-write-lands       a write inside a write limit is told and carried out; without it, told and stopped
  --limits-interrupt-core-0   core 0 takes the exception also where core 1 broke its limit; which of them holds on the chip is not known

  --battery            no USB cable; the steps cable 1 and cable 0 plug and pull it;
                       cable silent pulls it and the USB controller falls silent too
  --bootloader file    start through this bootloader, as the chip does after power and after every reset: a plain .boot file,
                       or the word shelf for m-bootloader 3.1, fetched if missing; flash --against always uses one
  --out folder  --json  --strict  --worn  --loss share  --flash file  --modules file  --erase-ms n
exit code 0: right, 1: something is wrong, 2: it could not run";

const VERBS: [&str; 15] = ["flash", "delay", "time", "compare", "play", "run", "cases", "shot", "listen", "load", "random", "link", "probe", "fetch", "help"];
const TAKES_A_VALUE: [&str; 42] = ["--skip", "--by-times", "--keep-times", "--keep-prints", "--given-prints", "--plant", "--fault", "--from", "--turn", "--uneven", "--stalls", "--restart", "--bootloader", "--faults", "--against", "--cuts", "--erase-ms", "--limit", "--script", "--listing", "--disassembly", "--read", "--floats", "--times", "--within", "--mc420", "--midi", "--seconds", "--share", "--players", "--at", "--out", "--loss", "--flash", "--modules", "--interval", "--cases", "--symbols", "--seed", "--runs", "--between", "--prove-only"];
const FAULTS_WITHIN_SECONDS: u64 = 60;
const MISSES_TOLD: usize = 10;
const USB_RATE: u32 = 48_000;
const SWITCHES: [&str; 10] = ["--limited-write-lands", "--limits-interrupt-core-0", "--battery", "--check", "--go-on", "--usb-audio", "--silent", "--json", "--strict", "--worn"];
const SECTOR_ERASES_A_BLOCK_TAKES: u64 = 5;
const PLACES_OF_THE_CASES: [&str; 2] = ["instrument/cases", "/data/workspace/smk37-instrument/instrument/cases"];

struct Asked { firmware: Option<String>, verb: String, rest: Vec<String>, options: Vec<(String, String)>, examination: OnceLock<&'static Examination> }

impl Asked {
    fn read(arguments: Vec<String>) -> Result<Asked, String> {
        let (mut plain, mut options, mut all) = (vec![], vec![], arguments.into_iter());
        while let Some(a) = all.next() {
            if TAKES_A_VALUE.contains(&a.as_str()) || random::OPTIONS.contains(&a.as_str()) { let value = all.next().ok_or_else(|| format!("{a} needs a value"))?; options.push((a, value)); }
            else if SWITCHES.contains(&a.as_str()) { options.push((a, String::new())); }
            else if a == "--help" || a == "-h" { plain.insert(0, "help".into()); }
            else if a.starts_with("--") { return Err(format!("{a} is not known\n\n{HELP}")); }
            else { plain.push(a); }
        }
        let at = plain.iter().take(2).position(|p| VERBS.contains(&p.as_str())).ok_or(HELP)?;
        let rest = plain.split_off(at + 1);
        let verb = plain.pop().unwrap_or_default();
        Ok(Asked { firmware: plain.pop(), verb, rest, options, examination: OnceLock::new() })
    }
    fn has(&self, name: &str) -> bool { self.options.iter().any(|o| o.0 == name) }
    fn value(&self, name: &str) -> Option<&str> { self.options.iter().rev().find(|o| o.0 == name).map(|o| o.1.as_str()) }
    fn number<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>, String> { self.value(name).map(|v| v.parse().map_err(|_| format!("{name} {v} is not a number"))).transpose() }
    fn build(&self) -> Result<Build, String> {
        let mut build = Build::of(self.firmware.as_deref())?;
        if let Some(path) = self.value("--symbols") { build.symbols = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?; }
        eprintln!("{}", build.name);
        let wishes = Wishes { checks: self.has("--check"), goes_on: self.has("--go-on"), faults: self.number("--faults")?, until_us: self.number::<u64>("--seconds")?.unwrap_or(FAULTS_WITHIN_SECONDS) * 1_000_000, turn: self.number("--turn")?, uneven: self.number("--uneven")?, from_us: self.number::<u64>("--from")?.unwrap_or(0) * 1000 };
        if !wishes.checks && (wishes.from_us > 0 || wishes.uneven.is_some()) { return Err("--from and --uneven belong to --check".into()); }
        if wishes.checks || wishes.faults.is_some() { self.examination.get_or_init(|| Box::leak(Box::new(Examination::of(&build, wishes)))); }
        Ok(build)
    }
    fn players(&self) -> Result<usize, String> { Ok(self.number("--players")?.unwrap_or_else(|| if std::env::var_os("CI").is_some() { std::thread::available_parallelism().map_or(2, |n| n.get()) } else { 4 })) }
    fn results(&self) -> PathBuf { self.value("--out").map(PathBuf::from).unwrap_or_else(|| builds::shelf().join("results")) }
    fn bootloader(&self) -> Result<Option<&'static [u8]>, String> { self.value("--bootloader").map(|asked| flash::bootloader_from(asked).map(|b| &*b.leak())).transpose() }
    fn setup(&self, radio: bool) -> Result<Setup, String> {
        let worn = self.has("--worn");
        let slow = self.number::<u32>("--erase-ms")?.map(|ms| FlashTimes { sector_us: ms as u64 * 1000, block_us: ms as u64 * SECTOR_ERASES_A_BLOCK_TAKES * 1000, ..FlashTimes::TYPICAL });
        Ok(Setup { strict: self.has("--strict"), reality: Reality { limited_write_lands: self.has("--limited-write-lands"), limits_interrupt_core_0: self.has("--limits-interrupt-core-0"), ..if worn { Reality::worn() } else { Reality::default() } }, flash_times: slow.or(worn.then_some(FlashTimes::TYPICAL)), radio, battery: self.has("--battery"), examine: self.examination.get().copied(), chip: None, bootloader: self.bootloader()?, turn: self.number("--turn")?.filter(|_| !self.has("--check")) })
    }
    fn keyboard(&self, build: &Build, radio: bool) -> Result<Keyboard, String> { self.keyboard_as(build, self.setup(radio)?) }
    fn keyboard_as(&self, build: &Build, setup: Setup) -> Result<Keyboard, String> {
        let flash = match (self.value("--flash"), self.value("--modules")) {
            (Some(path), _) => Some(read(path)?),
            (None, Some(bundle)) => Some(flash_with_modules(&build.package, &read(bundle)?)?),
            _ => None,
        };
        let mut k = Keyboard::on(&build.package, flash.as_deref(), setup)?;
        k.m.soc.radio.central.loss = self.number("--loss")?.unwrap_or(0.0);
        Ok(k)
    }
    fn again(&self, build: &Build) -> String { format!("smk37 {}{}", build.asked_as, self.options.iter().filter(|o| matches!(o.0.as_str(), "--bootloader" | "--strict" | "--limited-write-lands" | "--limits-interrupt-core-0" | "--worn" | "--loss" | "--flash" | "--modules" | "--erase-ms" | "--battery" | "--check" | "--from" | "--turn" | "--uneven" | "--faults") || (o.0 == "--seconds" && self.has("--faults"))).map(|o| format!(" {} {}", o.0, o.1)).collect::<String>().trim_end()) }
    fn repeated(&self, firmware: Option<&str>) -> String {
        let options = self.options.iter().filter(|o| o.0 != "--json").flat_map(|(name, value)| [name.as_str(), value.as_str()]).filter(|w| !w.is_empty());
        let words = ["smk37"].into_iter().chain(firmware).chain([self.verb.as_str()]).chain(self.rest.iter().map(String::as_str)).chain(options);
        words.map(|w| if w.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./:=,+@%".contains(&b)) { w.into() } else { format!("'{}'", w.replace('\'', "'\\''")) }).collect::<Vec<String>>().join(" ")
    }
    fn answer(&self, firmware: Option<&str>, right: bool, text: String, name: &str, json: Value) -> Answer {
        let again = self.repeated(firmware);
        Answer { right, text: if right { text } else { format!("{text}again: {again}\n") }, json: json!({"right": right, "again": again, name: json}) }
    }
}

fn read(path: &str) -> Result<Vec<u8>, String> { std::fs::read(path).map_err(|e| format!("{path}: {e}")) }

struct Answer { right: bool, text: String, json: Value }

fn right(text: String, json: Value) -> Result<Answer, String> { Ok(Answer { right: true, text, json }) }

fn shelf(asked: &Asked) -> Result<cases::Shelf, String> {
    let folder = asked.value("--cases").map(PathBuf::from).or_else(|| PLACES_OF_THE_CASES.iter().map(PathBuf::from).find(|p| p.is_dir())).ok_or("the cases are not here: give --cases folder")?;
    cases::Shelf::read(&folder, &asked.rest.iter().filter(|r| r.ends_with(".case")).map(PathBuf::from).collect::<Vec<_>>())
}

fn run_cases(asked: &Asked) -> Result<Answer, String> {
    let shelf = shelf(asked)?;
    let mut wanted: Vec<String> = asked.rest.iter().filter(|r| !r.ends_with(".case")).cloned().collect();
    for path in asked.rest.iter().filter(|r| r.ends_with(".case")) {
        let text = String::from_utf8(read(path)?).map_err(|e| format!("{path}: {e}"))?;
        wanted.extend(text.lines().filter_map(|l| l.strip_prefix("case ").map(String::from)));
    }
    if wanted.is_empty() { return Err("which cases? Parts of names, all, or ready; \"smk37 cases\" lists them".into()); }
    let share = asked.value("--share").map(|s| s.split_once('/').and_then(|(n, of)| Some((n.parse().ok()?, of.parse().ok().filter(|o| *o > 0)?))).ok_or("--share is n/of")).transpose()?;
    let way = asked.value("--mc420").map(|a| Ok::<_, String>(meet::way(a, asked.number("--interval")?.unwrap_or(9)))).transpose()?;
    let build = asked.build()?;
    let _playing = way.is_some().then(Playing::begin);
    let players = if way.is_some() { 1 } else { asked.players()? };
    let told = Told::of(&build);
    let poor = Poor { loss: asked.number("--loss")?.unwrap_or(0.0), stalls: asked.number("--stalls")?.unwrap_or(0.0) };
    let restart = asked.value("--restart").map(str::to_string);
    let partners = || -> Box<dyn Partner> { match &way { Some(way) => Box::new(RealPartner::new(way.clone(), poor, restart.clone(), told)), None => Box::new(StandIn::default()) } };
    let plant = match asked.value("--plant") { None => None, Some("still") => Some(cases::Planted::Still), Some("all") => Some(cases::Planted::All), Some(other) => return Err(format!("--plant {other}: still or all")) };
    if plant.is_some() && way.is_some() { return Err("faults are planted only with the stand-in for the MC-420, not with a real one".into()); }
    let order = cases::Order { battery: asked.has("--battery"), bootloader: asked.bootloader()?, examine: asked.examination.get().copied(), again: asked.again(&build), build: &build, shelf: &shelf, wanted, share, skipped: asked.value("--skip").map(|s| s.split(',').filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default(), by_times: asked.value("--by-times").map(PathBuf::from), keep_times: asked.value("--keep-times").map(PathBuf::from), players, results: asked.results(), partners: &partners, quiet: asked.has("--json"), between: asked.value("--between").map(String::from), plant, fault: asked.value("--fault").map(Fault::read).transpose()?, keep_prints: asked.value("--keep-prints").map(PathBuf::from), given_prints: asked.value("--given-prints").map(PathBuf::from) };
    let (right, json) = cases::run(&order)?;
    Ok(Answer { right, text: String::new(), json })
}

fn play_live(asked: &Asked) -> Result<Answer, String> {
    let build = asked.build()?;
    let mut k = asked.keyboard(&build, asked.value("--mc420").is_some())?;
    let way = asked.value("--mc420").map(|a| Ok::<_, String>(meet::way(a, asked.number("--interval")?.unwrap_or(9)))).transpose()?;
    if way.is_some() {
        k.wait(3000);
        k.bluetooth_visible()?;
    }
    let mut session = Session::new(k, way);
    let hands = play::play(&mut session, &play::Wishes { silent: asked.has("--silent"), midi: asked.value("--midi").map(String::from), seconds: asked.number("--seconds")? })?;
    let folder = builds::shelf().join("sessions");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let path = folder.join(format!("{stamp}.steps"));
    let end = session.k.microseconds();
    std::fs::write(&path, format!("0 record played\n{}{end} stop\n", hands.done)).map_err(|e| e.to_string())?;
    let pace = &session.pace;
    let again = format!("{} listen {}", asked.again(&build), path.display());
    let text = format!("{:.0} % of real speed at the end, {:.0} ms lost in {} slips\nagain, with sound file and a picture of each of the {} noted moments:\n{again}\n", pace.speed * 100.0, pace.time_lost_ms, pace.slips, hands.notes);
    right(text, json!({"speed": pace.speed, "lost_ms": pace.time_lost_ms, "slips": pace.slips, "again": again}))
}

fn steps_of(paths: &[String]) -> Result<Vec<steps::Step>, String> {
    let mut all = vec![];
    for path in paths { all.extend(steps::read(&String::from_utf8_lossy(&read(path)?)).map_err(|e| format!("{path}: {e}"))?); }
    Ok(all)
}

fn memory_at_the_end(asked: &Asked, build: &Build, k: &mut Keyboard) -> Result<Vec<(String, Vec<u8>)>, String> {
    asked.options.iter().filter(|(name, _)| name == "--read").map(|(_, wanted)| {
        let (name, count) = wanted.split_once(':').and_then(|(name, n)| Some((name, n.parse::<u32>().ok()?))).ok_or_else(|| format!("--read {wanted}: it is symbol:bytes"))?;
        let at = build.symbol(name).ok_or_else(|| format!("{} has no \"{name}\"", build.name))?;
        Ok((name.to_string(), (0..count).map(|i| fm1_core::Bus::read8(&mut k.m.soc, at + i)).collect()))
    }).collect()
}

fn listen(asked: &Asked) -> Result<Answer, String> {
    let mut steps = steps_of(&asked.rest)?;
    let build = asked.build()?;
    if asked.verb == "shot" {
        let last = steps.last().map_or(0, |s| s.at_us);
        let at_us = asked.number::<u64>("--at")?.map_or(last.max(2_000_000) + 300_000, |ms| ms * 1000);
        steps.push(steps::Step { at_us, words: vec!["picture".into(), "shot".into()] });
        steps.sort_by_key(|s| s.at_us);
    } else if steps.is_empty() { return Err("which steps? A file with a time in microseconds and an action in every line".into()); }
    let mut k = asked.keyboard(&build, false)?;
    if asked.has("--usb-audio") { k.m.soc.usb.audio_record(USB_RATE); }
    let mut player = steps::Player::into(&asked.results());
    let end = player.play(&mut k, &steps);
    let usb = if asked.has("--usb-audio") { player.keep_usb(&k)? } else { Value::Null };
    let heard: String = player.events.iter().map(|e| format!("{e}\n")).collect();
    let files: String = player.files.iter().map(|f| format!("{}\n", f.display())).collect();
    let text = format!("{heard}{files}{} missed blocks{}{}\n", player.starved, if player.starved > 0 && !asked.has("--strict") { ", counted without the times of the chip: --strict has them" } else { "" }, end.as_ref().err().map(|w| format!("\n{w}")).unwrap_or_default());
    let misses: Vec<Value> = k.m.soc.converter.misses.iter().map(|m| json!({"at_us": k.in_microseconds(m.began), "old_words": m.old_words, "words": m.words})).collect();
    let begun_us = steps.first().map_or(0, |s| s.at_us);
    let (at_the_start, later): (Vec<&Value>, Vec<&Value>) = misses.iter().partition(|m| m["at_us"].as_u64() < Some(begun_us));
    let text = at_the_start.last().map_or(text.clone(), |last| format!("{text}{} halves were not written anew in time before the first step, the last at {} us\n", at_the_start.len(), last["at_us"]));
    let text = later.iter().take(MISSES_TOLD).fold(text, |text, m| format!("{text}  at {} us the converter began a half with {} of {} words not written anew in time\n", m["at_us"], m["old_words"], m["words"]));
    let silent_start = k.m.soc.converter.before_the_first;
    let late = build.symbol("smk_sound").map(|at| k.word(at + 4));
    let text = late.map_or(text.clone(), |n| format!("{text}{n} blocks late by the firmware's own count, the start included\n"));
    let turn = k.longest_turn();
    let text = format!("{text}longest turn of the main loop after the start: {} ms, ended at {} us\n", turn.ms, turn.ended_at_us);
    let text = if usb.is_null() { text } else { format!("{text}usb {usb}\n") };
    let memory = memory_at_the_end(asked, &build, &mut k)?;
    let text = memory.iter().fold(text, |text, (name, bytes)| format!("{text}{name} {}\n", bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")));
    Ok(Answer { right: end.is_ok() && player.starved == 0, text, json: json!({"memory": memory.iter().cloned().collect::<std::collections::BTreeMap<_, _>>(), "events": player.events, "files": player.files, "missed": player.starved, "clock": if asked.has("--strict") { "chip" } else { "simple" }, "misses": misses, "halves_before_the_first_block": silent_start, "late_by_own_count": late, "halted": end.err(), "at_us": k.microseconds(), "usb_audio": usb, "longest_turn_ms": turn.ms, "longest_turn_ended_at_us": turn.ended_at_us}) })
}

fn time_of(asked: &Asked) -> Result<Answer, String> {
    let [image, symbols, call @ ..] = &asked.rest[..] else { return Err("time needs an image and its symbols".into()) };
    let text = |path: &str| Ok::<_, String>(String::from_utf8_lossy(&read(path)?).into_owned());
    let names = chip::Names::read(&text(symbols)?).map_err(|e| format!("{symbols}: {e}"))?;
    let mut script = match (asked.value("--script"), call) {
        (Some(path), []) => text(path)?,
        (None, [_, ..]) => time::one_call(call, asked.number("--times")?.unwrap_or(1)),
        _ => return Err("time needs either a function or --script file".into()),
    };
    if let (Some(limit), Some(name)) = (asked.number::<f64>("--limit")?, call.first()) { script += &format!("limit {name} {limit}\n"); }
    for (name, value) in &asked.options { if matches!(name.as_str(), "--read" | "--floats") { script += &format!("{} {value}\n", &name[2..]); } }
    let done = time::run(&read(image)?, &time::script(&script, &names)?, &asked.results(), asked.players()?)?;
    if let Some(path) = asked.value("--listing") {
        let disassembly = asked.value("--disassembly").map(text).transpose()?;
        std::fs::write(path, time::listing(time::first(&done), &names, disassembly.as_deref())).map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(asked.answer(None, time::right(&done), time::as_text(&done), "jobs", time::as_json(&done, &names)))
}

fn compared(asked: &Asked) -> Result<Answer, String> {
    let [a, b, ..] = &asked.rest[..] else { return Err("compare needs two packages, sounds, pictures or folders".into()) };
    let order = compare::Order { steps: steps_of(&asked.rest[2..])?, within_db: asked.number("--within")?, results: &asked.results(), keyboard: &|build| asked.keyboard(build, false) };
    let found = compare::run(a, b, order)?;
    Ok(asked.answer(None, found.same, found.text, "found", found.json))
}

fn answer(asked: &Asked) -> Result<Answer, String> {
    if !matches!(asked.verb.as_str(), "play" | "link") && !asked.has("--mc420") { right_of_way::stand_back(); }
    if asked.firmware.is_some() && matches!(asked.verb.as_str(), "time" | "compare") { return Err(format!("{} takes no firmware before it", asked.verb)); }
    match asked.verb.as_str() {
        "flash" => {
            let cuts = flash::Cuts::read(asked.value("--cuts"))?;
            let build = asked.build()?;
            let order = flash::Order { build: &build, against: asked.value("--against"), cuts, players: asked.players()?, setup: asked.setup(false)? };
            let (right, text, json) = flash::run(&order, &mut asked.keyboard(&build, false)?)?;
            Ok(asked.answer(Some(&build.asked_as), right, text, "flash", json))
        }
        "delay" => {
            let build = asked.build()?;
            let mut k = asked.keyboard_as(&build, Setup { strict: true, ..asked.setup(false)? })?;
            let keys = delay::measure(&mut k, asked.number("--limit")?.unwrap_or(delay::USUAL_LIMIT_MS))?;
            Ok(asked.answer(Some(&build.asked_as), keys.iter().all(|k| k["right"] == true), delay::as_text(&keys), "keys", json!(keys)))
        }
        "time" => time_of(asked),
        "compare" => compared(asked),
        "play" => play_live(asked),
        "run" => run_cases(asked),
        "cases" => { let list = shelf(asked)?.list(); right(list.clone(), json!(list.lines().collect::<Vec<_>>())) }
        "shot" | "listen" => listen(asked),
        "load" => {
            let sets = load::measure(&asked.build()?, asked.setup(false)?, &asked.rest)?;
            let limit = asked.number("--limit")?.unwrap_or_else(load::usual_limit_us);
            let right = sets.iter().all(|s| load::fits(s, limit));
            Ok(Answer { right, text: load::as_text(&sets, limit), json: json!(sets) })
        }
        "random" => {
            let build = asked.build()?;
            let ways: Vec<char> = asked.value("--setup").unwrap_or("S").chars().filter(|c| *c != ',').collect();
            if ways.is_empty() || ways.iter().any(|w| !"SKMA".contains(*w)) { return Err("--setup takes S, K, M and A".into()); }
            let map = asked.value("--map").map(PathBuf::from).or_else(|| PLACES_OF_THE_CASES.iter().map(|p| PathBuf::from(p).join("map.tsv")).find(|p| p.is_file())).filter(|_| build.symbol("smk_sound").is_some());
            let map = map.map(|path| std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))).transpose()?;
            let steps = asked.value("--steps").map(|path| std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}")).and_then(|text| steps::read(&text))).transpose()?;
            let results = asked.results();
            let order = random::Order { again: asked.again(&build), build: &build, setup: asked.setup(false)?, ways, map, seed: asked.number("--seed")?.unwrap_or(1), runs: asked.number("--runs")?.unwrap_or(1), seconds: asked.number("--seconds")?.unwrap_or(60), minutes: asked.number("--minutes")?, players: asked.players()?, results: &results, limit_us: asked.number("--limit")?, plant: asked.value("--plant").map(Plant::read).transpose()?, steps, reader: asked.value("--glass").map(|program| Reader::of(program, &build)).transpose()?, only: asked.value("--prove-only").map(|names| names.split(',').filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default() };
            let proves = asked.rest.iter().any(|r| r == "prove");
            let found = if proves { random::prove(&order)? } else { random::run(&order)? };
            Ok(Answer { right: found.iter().all(|f| f["right"] == true), text: if proves { random::proof_as_text(&found) } else { random::as_text(&found) }, json: json!(found) })
        }
        "link" => {
            let build = asked.build()?;
            let way = meet::way(asked.value("--mc420").ok_or("link needs --mc420 host:port")?, asked.number("--interval")?.unwrap_or(9));
            let _playing = Playing::begin();
            meet::meet(asked.keyboard(&build, true)?, way, asked.number("--seconds")?.unwrap_or(60))?;
            right(String::new(), Value::Null)
        }
        "probe" => { let build = asked.build()?; meet::probe(asked.keyboard(&build, true)?)?; right(String::new(), Value::Null) }
        "fetch" => { let build = builds::fetch_newest()?; right(format!("{}\n{}\n", build.name, build.folder.display()), json!({"build": build.name, "folder": build.folder})) }
        _ => right(format!("{HELP}\n"), json!(HELP)),
    }
}

fn caught(asked: &Asked) -> Result<Answer, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answer(asked))).unwrap_or_else(|why| Err(smk37_live::reason(why)))
}

fn examined(asked: &Asked) -> Result<Answer, String> {
    let done = caught(asked);
    let Some(e) = asked.examination.get() else { return done };
    if e.saw_nothing() { return Err(done.err().unwrap_or_else(|| format!("{} takes neither --check nor --faults", asked.verb))); }
    let (right, text, json) = e.told();
    let mut a = done.unwrap_or_else(|why| Answer { right: false, text: format!("{why}\n"), json: json!({"why": why}) });
    if !a.json.is_object() { a.json = json!({"found": a.json}); }
    a.json["examined"] = json;
    Ok(Answer { right: a.right && right, text: a.text + &text, json: a.json })
}

fn main() -> ExitCode {
    std::panic::set_hook(Box::new(|_| {}));
    let done = Asked::read(std::env::args().skip(1).collect()).and_then(|asked| examined(&asked).map(|a| (a, asked.has("--json"))));
    match done {
        Ok((a, as_json)) => {
            if as_json { println!("{}", a.json); } else { print!("{}", a.text); }
            ExitCode::from(!a.right as u8)
        }
        Err(why) => { eprintln!("{why}"); ExitCode::from(2) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(line: &str) -> Result<Asked, String> { Asked::read(line.split(' ').map(String::from).collect()) }

    #[test]
    fn the_firmware_may_be_left_out() {
        let a = asked("run loops --share 1/4 all").unwrap();
        assert_eq!((a.firmware.as_deref(), a.verb.as_str(), a.rest.len(), a.value("--share")), (None, "run", 2, Some("1/4")));
        let a = asked("some.fwsc play --silent").unwrap();
        assert_eq!((a.firmware.as_deref(), a.verb.as_str(), a.has("--silent")), (Some("some.fwsc"), "play", true));
        assert!(asked("--nonsense play").is_err() && asked("some.fwsc").is_err());
    }
}
