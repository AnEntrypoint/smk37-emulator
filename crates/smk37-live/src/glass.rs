use crate::builds::Build;
use crate::keyboard::Keyboard;
use fm1_core::Bus;
use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

const HEAD: &[u8; 4] = b"GLS1";
const PIXELS: usize = 240 * 240;
const RESTING_TOLD_EVERY_US: u64 = 250_000;

#[derive(Clone, Debug)]
pub struct Wanted { name: String, at: u32, size: u32 }

#[derive(Clone, Debug)]
pub struct Reader { program: String, wants: Vec<Wanted> }

pub struct Glass { child: Child, to: Option<ChildStdin>, from: BufReader<ChildStdout>, wants: Vec<Wanted>, seen: u64, told_at_us: u64 }

impl Reader {
    pub fn of(program: &str, build: &Build) -> Result<Reader, String> {
        let told = Command::new(program).arg("--wants").output().map_err(|e| format!("{program}: {e}"))?;
        let names = String::from_utf8_lossy(&told.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>();
        if names.is_empty() { return Err(format!("{program} --wants names no variable")); }
        let wants = names.into_iter().map(|name| match (build.symbol(&name), build.size_of(&name)) {
            (Some(at), Some(size)) => Ok(Wanted { name, at, size }),
            _ => Err(format!("{} has no variable {name}, which {program} wants", build.name)),
        }).collect::<Result<_, _>>()?;
        Ok(Reader { program: program.into(), wants })
    }
    pub fn begin(&self) -> Result<Glass, String> {
        let mut child = Command::new(&self.program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| format!("{}: {e}", self.program))?;
        let (to, from) = (child.stdin.take(), child.stdout.take().ok_or("the reader of the screen has no output")?);
        Ok(Glass { child, to, from: BufReader::new(from), wants: self.wants.clone(), seen: 0, told_at_us: 0 })
    }
}

fn record(at_us: u64, variables: &[(&str, Vec<u8>)], glass: &[u16], pads: &[u32]) -> Vec<u8> {
    let mut out = HEAD.to_vec();
    out.extend(at_us.to_le_bytes());
    out.extend((variables.len() as u16).to_le_bytes());
    for (name, bytes) in variables {
        out.push(name.len() as u8);
        out.extend(name.as_bytes());
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
    }
    out.extend(glass.iter().take(PIXELS).flat_map(|p| p.to_le_bytes()));
    out.extend(pads.iter().flat_map(|p| p.to_le_bytes()));
    out
}

fn contradictions(line: &str) -> Result<Vec<String>, String> {
    let told: Value = serde_json::from_str(line).map_err(|e| format!("the reader of the screen said \"{}\": {e}", line.trim()))?;
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), String::from);
    Ok(told["wrong"].as_array().into_iter().flatten().map(|w| if w["what"].is_null() { text(w) } else { format!("{}: {}", text(&w["what"]), text(&w["shown"])) }).collect())
}

impl Glass {
    pub fn look(&mut self, k: &mut Keyboard) -> Result<Vec<String>, String> {
        let mut mixed = DefaultHasher::new();
        k.m.soc.lcd.fb.hash(&mut mixed);
        let (now, at_us) = (mixed.finish(), k.microseconds());
        if now == self.seen && at_us < self.told_at_us + RESTING_TOLD_EVERY_US { return Ok(vec![]); }
        (self.seen, self.told_at_us) = (now, at_us);
        let mut variables = vec![];
        for one in &self.wants { variables.push((one.name.as_str(), (0..one.size).map(|i| k.m.soc.read8(one.at + i)).collect::<Vec<u8>>())); }
        let bytes = record(at_us, &variables, &k.m.soc.lcd.fb, &k.pads());
        let sent = self.to.as_mut().map(|to| to.write_all(&bytes).and_then(|()| to.flush()));
        let mut line = String::new();
        if !matches!(sent, Some(Ok(()))) || self.from.read_line(&mut line).is_err() || line.is_empty() { return Err(format!("the reader of the screen ended: {:?}", self.child.wait())); }
        contradictions(&line)
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        self.to = None;
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_has_its_parts_in_their_places() {
        let bytes = record(7, &[("live", vec![1, 2, 3])], &[0x1234; PIXELS], &[0x30; 16]);
        assert_eq!(bytes[..14], [b'G', b'L', b'S', b'1', 7, 0, 0, 0, 0, 0, 0, 0, 1, 0]);
        assert_eq!(bytes[14..26], [4, b'l', b'i', b'v', b'e', 3, 0, 0, 0, 1, 2, 3]);
        assert_eq!(bytes[26..28], [0x34, 0x12]);
        assert_eq!(bytes.len(), 26 + 2 * PIXELS + 4 * 16);
    }

    #[test]
    fn an_answer_names_what_contradicts() {
        assert_eq!(contradictions(r#"{"wrong":[{"what":"tempo","shown":"120 and 121","is":""}],"drawing":false}"#).unwrap(), ["tempo: 120 and 121"]);
        assert!(contradictions(r#"{"wrong":[],"drawing":true}"#).unwrap().is_empty() && contradictions("no").is_err());
    }
}
