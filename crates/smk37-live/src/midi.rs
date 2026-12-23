use std::collections::BTreeMap;

pub const LINK: [u8; 5] = [0xF0, 0x7D, 0x4D, 0x34, 1];
pub const HELLO: u8 = 0x41;
pub const ANNOUNCE: u8 = 0x01;

#[derive(Default)]
pub struct Unpacker { running: u8, sysex: Option<Vec<u8>> }

impl Unpacker {
    pub fn feed(&mut self, packet: &[u8]) -> Vec<Vec<u8>> {
        let (mut out, mut at) = (vec![], 1);
        while at < packet.len() {
            let mut byte = packet[at];
            if let Some(open) = self.sysex.as_mut().filter(|_| byte < 0x80) {
                open.push(byte);
                at += 1;
                continue;
            }
            if byte >= 0x80 {
                at += 1;
                let Some(&next) = packet.get(at) else { break };
                byte = next;
                if byte >= 0x80 {
                    at += 1;
                    match byte {
                        0xF8.. => { out.push(vec![byte]); continue; }
                        0xF7 => {
                            if let Some(mut whole) = self.sysex.take() { whole.push(0xF7); out.push(whole); }
                            continue;
                        }
                        0xF0 => { self.sysex = Some(vec![0xF0]); continue; }
                        _ => self.running = byte,
                    }
                }
            }
            let size = match self.running & 0xF0 { 0xC0 | 0xD0 => 1, 0xF0 if self.running == 0xF2 => 2, 0xF0 if matches!(self.running, 0xF1 | 0xF3) => 1, 0xF0 => 0, _ => 2 };
            let end = (at + size).min(packet.len());
            if self.running != 0 { out.push(std::iter::once(self.running).chain(packet[at..end].iter().copied()).collect()); }
            at = end.max(at + (size == 0 && byte < 0x80) as usize);
        }
        out
    }
}

pub fn kind(message: &[u8]) -> String {
    if message.starts_with(&LINK) && message.len() > 6 {
        let name = match message[5] {
            0x01 => "ANNOUNCE", 0x0F => "BYE", 0x10 => "TIME", 0x11 => "LOOP", 0x12 => "NAME", 0x13 => "VALUES", 0x14 => "HOLD", 0x15 => "UNDO",
            0x16 => "LEVEL", 0x17 => "BEAT", 0x18 => "PLACES IN USE", 0x19 => "SYNTH", 0x1A => "SYNTH TEXT", 0x1B => "NOT THERE", 0x1C => "STATES",
            0x1D => "OUTLINE", 0x1E => "HOLDS", 0x1F => "PENDING", 0x41 => "HELLO", 0x42 => "MODE", 0x43 => "TEMPO", 0x45 => "REFRESH", 0x46 => "PLACES",
            other => return format!("UNKNOWN {other:02X}"),
        };
        return name.into();
    }
    match message.first().copied().unwrap_or(0) {
        0xF8 => "clock".into(),
        0xFA..=0xFC => "transport".into(),
        0xF0 => "other sysex".into(),
        0x80..=0x9F => "note".into(),
        0xB0..=0xBF => "control".into(),
        _ => "other".into(),
    }
}

#[derive(Default)]
pub struct Traffic { unpacker: Unpacker, pub packets: u64, pub bytes: u64, pub kinds: BTreeMap<String, u64>, pub last: Vec<Vec<u8>> }

impl Traffic {
    pub fn count(&mut self, packet: &[u8]) {
        self.packets += 1;
        self.bytes += packet.len() as u64;
        for message in self.unpacker.feed(packet) {
            *self.kinds.entry(kind(&message)).or_default() += 1;
            self.last.push(message);
        }
        let old = self.last.len().saturating_sub(256);
        self.last.drain(..old);
    }
    pub fn of(&self, kind: &str) -> u64 { self.kinds.get(kind).copied().unwrap_or(0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_come_out_of_packets_whole() {
        let mut u = Unpacker::default();
        assert_eq!(u.feed(&[0xAA, 0xE0, 0xF8, 0xE3, 0x80, 0x35, 0x00]), [vec![0xF8], vec![0x80, 0x35, 0x00]]);
        assert_eq!(u.feed(&[0x80, 0x81, 0x90, 60, 100, 62, 90]), [vec![0x90, 60, 100], vec![0x90, 62, 90]]);
        assert!(u.feed(&[0x80, 0x81, 0xF0, 0x7D, 0x4D]).is_empty());
        assert_eq!(u.feed(&[0x80, 0x34, 0x01, 0x82, 0xF8, 0x0F, 0x83, 0xF7]), [vec![0xF8], vec![0xF0, 0x7D, 0x4D, 0x34, 1, 0x0F, 0xF7]]);
    }
}
