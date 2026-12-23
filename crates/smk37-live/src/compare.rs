use crate::builds::Build;
use crate::keyboard::Keyboard;
use crate::{crew, load, steps, unpng};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

const COMPARED: [&str; 3] = ["wav", "png", "ppm"];
const QUIETEST: f64 = 1e-6;
const USUAL_STEPS: &str = "2500000 picture start\n2500000 record played\n2600000 midi 903c64\n3000000 midi 803c00\n3000000 midi 912464\n3400000 midi 812400\n3400000 midi 923c64\n3400000 midi 924364\n4000000 midi 823c00\n4000000 midi 824300\n4000000 midi 942464\n4400000 button 13 1\n4600000 button 13 0\n5000000 stop\n5000000 picture end\n";

enum Thing { Sound { rate: u32, channels: usize, samples: Vec<i16> }, Picture { width: usize, height: usize, dots: Vec<u8> } }

pub struct Found { pub same: bool, pub text: String, pub json: Value }

fn differs(text: impl Into<String>) -> Found {
    let text = text.into();
    Found { same: false, json: json!({"same": false, "why": text}), text }
}

fn wav(file: &[u8]) -> Result<Thing, String> {
    let (mut rest, mut form) = (file.get(12..).ok_or("the WAV is cut short")?, None);
    while rest.len() >= 8 {
        let length = u32::from_le_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let body = &rest[8..(8 + length).min(rest.len())];
        match &rest[..4] {
            b"fmt " if length >= 16 && body.len() >= 16 => form = Some((u16::from_le_bytes([body[0], body[1]]), u16::from_le_bytes([body[2], body[3]]) as usize, u32::from_le_bytes([body[4], body[5], body[6], body[7]]), u16::from_le_bytes([body[14], body[15]]))),
            b"data" => return match form {
                _ if body.len() < length => Err("the WAV is cut short".into()),
                Some((1, channels, rate, 16)) if channels > 0 && rate > 0 => Ok(Thing::Sound { rate, channels, samples: body.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]])).collect() }),
                _ => Err("this WAV cannot be read: only 16-bit PCM can".into()),
            },
            _ => {}
        }
        rest = rest.get(8 + length + length % 2..).unwrap_or(&[]);
    }
    Err("the WAV has no sound in it".into())
}

fn ppm(file: &[u8]) -> Result<Thing, String> {
    let (mut at, mut words) = (0, vec![]);
    while words.len() < 4 {
        while file.get(at).is_some_and(u8::is_ascii_whitespace) { at += 1; }
        let from = at;
        while file.get(at).is_some_and(|b| !b.is_ascii_whitespace()) { at += 1; }
        if from == at { return Err("the PPM is cut short".into()); }
        words.push(String::from_utf8_lossy(&file[from..at]).into_owned());
    }
    let number = |i: usize| words[i].parse::<usize>().ok();
    let (Some(width), Some(height), Some(255)) = (number(1), number(2), number(3)) else { return Err("this PPM cannot be read: only 8-bit RGB without remarks can".into()) };
    let dots = file.get(at + 1..).filter(|d| width > 0 && width.checked_mul(height).and_then(|n| n.checked_mul(3)) == Some(d.len())).ok_or("the PPM has another size than it says")?.to_vec();
    Ok(Thing::Picture { width, height, dots })
}

fn understood(file: &[u8]) -> Option<Result<Thing, String>> {
    if file.starts_with(b"RIFF") && file.get(8..12) == Some(&b"WAVE"[..]) { return Some(wav(file)); }
    if file.starts_with(b"\x89PNG") { return Some(unpng::read(file).map(|(width, height, dots)| Thing::Picture { width, height, dots })); }
    file.starts_with(b"P6").then(|| ppm(file))
}

fn level(samples: impl Iterator<Item = f64>, count: usize) -> f64 { (samples.map(|s| s * s).sum::<f64>() / count.max(1) as f64).sqrt().max(QUIETEST) }

fn sounds(rate: u32, channels: usize, a: &[i16], b: &[i16], within_db: Option<f64>) -> Found {
    let count = a.len().min(b.len());
    let first = (0..count).find(|&i| a[i] != b[i]).or((a.len() != b.len()).then_some(count));
    let Some(first) = first else { return Found { same: true, text: "the same sound, sample for sample".into(), json: json!({"same": true, "frames": [a.len() / channels, b.len() / channels]}) } };
    let of = |s: &[i16]| level(s.iter().map(|v| *v as f64), s.len());
    let apart = level((0..count).map(|i| a[i] as f64 - b[i] as f64), count);
    let (difference, louder) = (20.0 * (apart / of(&a[..count])).log10(), 20.0 * (of(b) / of(a)).log10());
    let most = (0..count).map(|i| (a[i] as i32 - b[i] as i32).unsigned_abs()).max().unwrap_or(0);
    let (frame, same) = (first / channels, a.len() == b.len() && within_db.is_some_and(|w| difference <= -w));
    let first_ms = frame as f64 * 1000.0 / rate as f64;
    let length = if a.len() == b.len() { String::new() } else { format!(", {} and {} frames long", a.len() / channels, b.len() / channels) };
    Found {
        same,
        text: format!("the difference is {difference:.1} dB against the first, at most {most}; the second is {louder:+.2} dB; first other sample {frame} ({first_ms:.2} ms){length}"),
        json: json!({"same": same, "difference_db": difference, "level_db": louder, "most": most, "first_frame": frame, "first_ms": first_ms, "frames": [a.len() / channels, b.len() / channels]}),
    }
}

fn pictures(width: usize, a: &[u8], b: &[u8]) -> Found {
    let other: Vec<(usize, usize)> = a.chunks(3).zip(b.chunks(3)).enumerate().filter(|(_, (p, q))| p != q).map(|(i, _)| (i % width, i / width)).collect();
    let Some(&(x, y)) = other.first() else { return Found { same: true, text: "the same picture, dot for dot".into(), json: json!({"same": true}) } };
    let (left, right) = other.iter().fold((x, x), |(l, r), d| (l.min(d.0), r.max(d.0)));
    let bottom = other.iter().map(|d| d.1).max().unwrap_or(y);
    let (w, h) = (right - left + 1, bottom - y + 1);
    Found {
        same: false,
        text: format!("{} dots differ, the first at {x}, {y}, all within {w} x {h} at {left}, {y}", other.len()),
        json: json!({"same": false, "dots": other.len(), "first": [x, y], "rectangle": {"x": left, "y": y, "width": w, "height": h}}),
    }
}

fn things(a: &Thing, b: &Thing, within_db: Option<f64>) -> Found {
    match (a, b) {
        (Thing::Sound { rate, channels, samples }, Thing::Sound { rate: r, channels: c, samples: s }) if (rate, channels) == (r, c) => sounds(*rate, *channels, samples, s, within_db),
        (Thing::Sound { rate, channels, .. }, Thing::Sound { rate: r, channels: c, .. }) => differs(format!("{rate} Hz with {channels} channels against {r} Hz with {c}")),
        (Thing::Picture { width, height, dots }, Thing::Picture { width: w, height: h, dots: d }) if (width, height) == (w, h) => pictures(*width, dots, d),
        (Thing::Picture { width, height, .. }, Thing::Picture { width: w, height: h, .. }) => differs(format!("{width} x {height} dots against {w} x {h}")),
        _ => differs("a sound against a picture"),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> { std::fs::read(path).map_err(|e| format!("{}: {e}", path.display())) }

fn thing_at(path: &Path) -> Result<Thing, String> {
    understood(&read(path)?).unwrap_or_else(|| Err("neither a sound nor a picture".into())).map_err(|why| format!("{}: {why}", path.display()))
}

fn names_in(folder: &Path) -> Result<BTreeSet<String>, String> {
    let all = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    Ok(all.filter_map(|f| f.ok()?.file_name().into_string().ok()).filter(|n| n.rsplit_once('.').is_some_and(|(_, end)| COMPARED.contains(&end))).collect())
}

fn folders(a: &Path, b: &Path, within_db: Option<f64>) -> Result<Found, String> {
    let (here, there) = (names_in(a)?, names_in(b)?);
    if here.is_empty() && there.is_empty() { return Err(format!("no sound or picture in {} or {}", a.display(), b.display())); }
    let (mut same, mut text, mut files) = (true, String::new(), vec![]);
    for name in here.union(&there) {
        let found = match (here.contains(name), there.contains(name)) {
            (true, true) => things(&thing_at(&a.join(name))?, &thing_at(&b.join(name))?, within_db),
            (first, _) => differs(if first { "only in the first" } else { "only in the second" }),
        };
        same &= found.same;
        text += &format!("{} {name}: {}\n", if found.same { "ok  " } else { "FAIL" }, found.text);
        files.push(json!({"name": name, "found": found.json}));
    }
    Ok(Found { same, text, json: json!({"same": same, "files": files}) })
}

fn is_a_build(path: &str) -> Result<bool, String> {
    let path = Path::new(path);
    if !path.exists() && path.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) { return Ok(true); }
    if path.is_dir() { return Ok(path.join("package.fwsc").exists()); }
    Ok(understood(&read(path)?).is_none())
}

pub struct Order<'a> {
    pub steps: Vec<steps::Step>,
    pub within_db: Option<f64>,
    pub results: &'a Path,
    pub keyboard: &'a (dyn Fn(&Build) -> Result<Keyboard, String> + Sync),
}

struct Played { missed: u64, halted: Option<String>, files: Vec<std::path::PathBuf> }

fn played(build: &Build, folder: &Path, order: &Order) -> Result<Played, String> {
    for name in names_in(folder).unwrap_or_default() { std::fs::remove_file(folder.join(&name)).map_err(|e| format!("{name}: {e}"))?; }
    let mut k = (order.keyboard)(build)?;
    let mut player = steps::Player::into(folder);
    let halted = player.play(&mut k, &order.steps).err();
    Ok(Played { missed: player.starved, halted, files: player.files })
}

fn times(builds: &[Build]) -> Result<(String, Value), String> {
    if let Some(without) = builds.iter().find(|b| b.symbol("instrument_cost").is_none()) { return Ok((format!("time: {} does not count its time, so it is not compared\n", without.name), Value::Null)); }
    let all = builds.iter().map(|build| load::measure(build, crate::keyboard::Setup::default(), &[])).collect::<Result<Vec<_>, _>>()?;
    let mut text = String::new();
    for (a, b) in all[0].iter().zip(&all[1]) {
        let us = |set: &Value, what: &str| set["parts"]["whole"][what].as_f64().unwrap_or(0.0);
        text += &format!("time: {}: mean {:.0} and {:.0} us, most {:.0} and {:.0} us\n", a["set"].as_str().unwrap_or(""), us(a, "mean_us"), us(b, "mean_us"), us(a, "most_us"), us(b, "most_us"));
    }
    Ok((text, json!(all)))
}

fn packages(a: &str, b: &str, order: &Order) -> Result<Found, String> {
    let builds = [Build::of(Some(a))?, Build::of(Some(b))?];
    let places = [order.results.join("first"), order.results.join("second")];
    let sides: Vec<usize> = vec![0, 1];
    let mut ends = vec![];
    for end in crew::each(2, &sides, |&i| played(&builds[i], &places[i], order)) { ends.push(end??); }
    let mut found = if ends.iter().all(|e| e.files.is_empty()) { Found { same: true, text: String::new(), json: json!({"files": []}) } } else { folders(&places[0], &places[1], order.within_db)? };
    for (build, end) in builds.iter().zip(&ends) {
        if let Some(why) = &end.halted { found.same = false; found.text += &format!("FAIL {}: {why}\n", build.name); }
    }
    if ends[0].missed != ends[1].missed { found.same = false; found.text += &format!("FAIL {} and {} missed blocks\n", ends[0].missed, ends[1].missed); }
    let (text, time) = times(&builds)?;
    Ok(Found { same: found.same, text: found.text + &text, json: json!({"same": found.same, "builds": [builds[0].name, builds[1].name], "files": found.json["files"], "missed": [ends[0].missed, ends[1].missed], "halted": [ends[0].halted, ends[1].halted], "time": time}) })
}

pub fn run(a: &str, b: &str, mut order: Order) -> Result<Found, String> {
    match (is_a_build(a)?, is_a_build(b)?) {
        (true, true) => {
            if order.steps.is_empty() { order.steps = steps::read(USUAL_STEPS)?; }
            packages(a, b, &order)
        }
        (false, false) if !order.steps.is_empty() => Err("steps are played on packages, not on sounds or pictures".into()),
        (false, false) if Path::new(a).is_dir() && Path::new(b).is_dir() => folders(Path::new(a), Path::new(b), order.within_db),
        (false, false) => things_of(a, b, order.within_db),
        _ => Err(format!("{a} and {b} are not of one kind")),
    }
}

fn things_of(a: &str, b: &str, within_db: Option<f64>) -> Result<Found, String> {
    let mut found = things(&thing_at(Path::new(a))?, &thing_at(Path::new(b))?, within_db);
    found.text = format!("{} {}\n", if found.same { "ok  " } else { "FAIL" }, found.text);
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{picture, wav};

    fn thing(file: &[u8]) -> Thing { understood(file).unwrap().ok().unwrap() }

    #[test]
    fn sounds_are_told_apart_by_level_and_place() {
        let a: Vec<i16> = (0..2000).map(|i| if i % 8 < 4 { 1000 } else { -1000 }).collect();
        let mut b = a.clone();
        b[1001] += 100;
        let file = |s: &[i16]| thing(&wav::file(s, 2, 44118));
        assert!(things(&file(&a), &file(&a), None).same);
        let found = things(&file(&a), &file(&b), None);
        assert_eq!((found.same, found.json["first_frame"].as_u64(), found.json["most"].as_u64()), (false, Some(500), Some(100)));
        let db = found.json["difference_db"].as_f64().unwrap();
        assert!((db + 53.01).abs() < 0.01, "{db}");
        assert!(things(&file(&a), &file(&b), Some(50.0)).same && !things(&file(&a), &file(&b), Some(60.0)).same);
        assert!(!things(&file(&a), &file(&a[..1000]), Some(10.0)).same);
        assert!(understood(&wav::file(&a, 2, 44118)[..100]).unwrap().is_err());
    }

    #[test]
    fn pictures_are_told_apart_by_dot_and_rectangle() {
        let a = vec![7u8; 10 * 6 * 3];
        let mut b = a.clone();
        for (x, y) in [(4, 2), (3, 4)] { b[(y * 10 + x) * 3 + 1] = 9; }
        let as_ppm = [&b"P6 10 6 255\n"[..], &b].concat();
        assert!(things(&thing(&picture::png(10, 6, &b)), &thing(&as_ppm), None).same);
        let found = things(&thing(&picture::png(10, 6, &a)), &thing(&as_ppm), None);
        assert_eq!((&found.json["first"], &found.json["rectangle"]), (&json!([4, 2]), &json!({"x": 3, "y": 2, "width": 2, "height": 3})));
        assert!(!things(&thing(&picture::png(6, 10, &a)), &thing(&as_ppm), None).same && !things(&thing(&as_ppm), &thing(&wav::file(&[1, 2], 2, 44118)), None).same);
    }

    #[test]
    fn the_usual_steps_can_be_read() { assert!(steps::read(USUAL_STEPS).unwrap().len() > 10); }
}
