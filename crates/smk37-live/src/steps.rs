use crate::keyboard::{Keyboard, WAV_RATE};
use crate::{picture, wav};
use fm1_soc::{smk, Action};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Step { pub at_us: u64, pub words: Vec<String> }

pub fn read(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = vec![];
    for (n, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        let mut words = line.split_whitespace().map(String::from);
        let at_us = words.next().and_then(|w| w.parse().ok()).ok_or_else(|| format!("line {}: a step starts with its time in microseconds", n + 1))?;
        steps.push(Step { at_us, words: words.collect() });
    }
    if steps.windows(2).any(|w| w[0].at_us > w[1].at_us) { return Err("the steps are not in order of time".into()); }
    Ok(steps)
}

pub fn write(steps: &[Step]) -> String { steps.iter().map(|s| format!("{} {}\n", s.at_us, s.words.join(" "))).collect() }

pub fn as_words(action: &Action) -> Option<String> {
    Some(match *action {
        Action::Key { id, down } if id >= smk::BTN0 => format!("button {} {}", id - smk::BTN0, down as u8),
        Action::Key { id, down } => format!("key {id} {}", down as u8),
        Action::Vel { us } => format!("velocity {us}"),
        Action::Adc { ch, value } => format!("analog {ch} {value}"),
        Action::Enc { enc, clicks } => format!("knob {enc} {clicks}"),
        _ => return None,
    })
}

fn bytes(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.is_ascii() { return Err(format!("{hex} is not hexadecimal")); }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(hex.get(i..i + 2).unwrap_or("?"), 16).map_err(|_| format!("{hex} is not hexadecimal"))).collect()
}

fn loudest(samples: &[i16]) -> u32 { samples.iter().map(|s| s.unsigned_abs() as u32).max().unwrap_or(0) }

struct Take { name: String, from: usize, starved: u64, began_us: u64, usb_empty: u64, usb_underruns: u64 }

pub struct Player { folder: PathBuf, take: Option<Take>, heard_from: usize, pub events: Vec<Value>, pub files: Vec<PathBuf>, pub starved: u64 }

impl Player {
    pub fn into(folder: &Path) -> Player { Player { folder: folder.into(), take: None, heard_from: 0, events: vec![], files: vec![], starved: 0 } }

    fn keep(&mut self, name: &str, content: Vec<u8>) -> Result<(), String> {
        if name.contains(['/', '\\']) { return Err(format!("{name} is not a plain file name")); }
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let path = self.folder.join(name);
        std::fs::write(&path, content).map_err(|e| format!("{}: {e}", path.display()))?;
        self.files.push(path);
        Ok(())
    }

    pub fn step(&mut self, k: &mut Keyboard, step: &Step) -> Result<(), String> {
        let word = |i: usize| step.words.get(i).map(String::as_str).unwrap_or("");
        let n = |i: usize| word(i).parse::<i64>().map_err(|_| format!("{} {}: number {i} is missing", step.at_us, step.words.join(" ")));
        match word(0) {
            "cable" if word(1) == "silent" => k.cable_pulled_and_controller_silent(),
            "cable" => k.cable(n(1)? != 0),
            "midi" => k.send(&bytes(word(1))?),
            "key" => { k.act(Action::Key { id: n(1)? as u8, down: n(2)? != 0 }); }
            "button" => { k.button(n(1)? as u8, n(2)? != 0); }
            "velocity" => { k.act(Action::Vel { us: n(1)? as u32 }); }
            "analog" => { k.act(Action::Adc { ch: n(1)? as u8, value: n(2)? as u16 }); }
            "knob" => { k.act(Action::Enc { enc: n(1)? as u8, clicks: n(2)? as i32 }); }
            "picture" => { let content = picture::panel(k); self.keep(&format!("{}.png", word(1)), content)?; }
            "screen" => { let content = picture::screen(k); self.keep(&format!("{}.png", word(1)), content)?; }
            "listen" => self.heard_from = k.m.soc.periph.audio.len(),
            "heard" => self.events.push(json!({"at_us": k.microseconds(), "heard": word(1), "loudest": loudest(&k.m.soc.periph.audio[self.heard_from..])})),
            "record" => self.take = Some(Take { name: word(1).into(), from: k.m.soc.periph.audio.len() & !1, starved: k.starved(), began_us: k.microseconds(), usb_empty: k.m.soc.usb.audio_empty, usb_underruns: k.m.soc.usb.audio_underruns }),
            "stop" => self.end_take(k)?,
            "mark" => { let content = picture::panel(k); self.keep(&format!("mark-{}.png", step.at_us), content)?; }
            "end" => {}
            other => return Err(format!("{} {other}: this step is not known", step.at_us)),
        }
        Ok(())
    }

    pub fn keep_usb(&mut self, k: &Keyboard) -> Result<Value, String> {
        let u = &k.m.soc.usb;
        let channels = u.audio_stream.as_ref().ok_or("the firmware offers no sound over USB")?.channels as u16;
        self.keep("usb-audio.wav", wav::file(&u.audio, channels, u.audio_rate))?;
        Ok(json!({"packets": u.audio_packets, "empty": u.audio_empty, "underruns": u.audio_underruns, "rate": u.audio_rate, "channels": channels, "empty_at_us": k.usb_empty_at}))
    }

    fn end_take(&mut self, k: &Keyboard) -> Result<(), String> {
        let Some(take) = self.take.take() else { return Ok(()) };
        let sound = &k.m.soc.periph.audio[take.from..];
        let starved = k.starved() - take.starved;
        self.starved += starved;
        self.events.push(json!({"take": take.name, "from_us": take.began_us, "to_us": k.microseconds(), "loudest": loudest(sound), "tail": loudest(&sound[sound.len().saturating_sub(WAV_RATE as usize / 2)..]), "missed": starved, "usb_empty": k.m.soc.usb.audio_empty - take.usb_empty, "usb_underruns": k.m.soc.usb.audio_underruns - take.usb_underruns}));
        self.keep(&format!("{}.wav", take.name), wav::file(sound, 2, WAV_RATE))
    }

    pub fn play(&mut self, k: &mut Keyboard, steps: &[Step]) -> Result<(), String> {
        for step in steps {
            k.run_until(step.at_us)?;
            self.step(k, step)?;
        }
        self.end_take(k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_done_can_be_read_back() {
        for (action, text) in [(Action::Key { id: smk::BTN0 + 3, down: true }, "button 3 1"), (Action::Enc { enc: 2, clicks: -4 }, "knob 2 -4")] {
            assert_eq!(as_words(&action).as_deref(), Some(text));
        }
        assert_eq!(read("5 midi 903c64\n\n9 end").unwrap().len(), 2);
        assert!(read("9 end\n5 end").is_err() && read("x end").is_err() && bytes("9").is_err() && bytes("903c64").is_ok());
    }
}
