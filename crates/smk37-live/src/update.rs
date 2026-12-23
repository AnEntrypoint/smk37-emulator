use crate::keyboard::{Keyboard, GLOBE, KNOB_BANK, REC};
use fm1_core::Bus;
use fm1_soc::fwsc;

const MAKER: u8 = 0x59;
const WHO: u8 = 0x11;
const READ: u8 = 0x30;
const BEGIN: [u8; 6] = [0xF0, 0x22, 0x24, 0x35, 0x7F, 0xF7];
const WORDS_FOR_THE_UPDATER_FROM: u32 = 0xE000_0000;
const FINISHED: u32 = 0xF000_0000;
const RECORD_OF_THE_STAGED_LOADER: u32 = 0x01C7_FD88;
const RECORD_BYTES: u32 = 80;
const HEADER_BLOCK: usize = 0x30;
const LARGEST_LOADER: usize = 512 << 10;
const ASKS_BEFORE_IT_READS_MS: u64 = 1500;
const HELD_FOR_YES_MS: u64 = 1200;
const WAYS_TO_SAY_YES: [&[u8]; 2] = [&[KNOB_BANK, REC], &[GLOBE]];

#[derive(Debug, PartialEq)]
pub enum Served { Staged(usize), Finished }

type Seen<'a> = &'a mut dyn FnMut(&Keyboard);

fn in_sevens(from: &[u8]) -> Vec<u8> {
    let (mut out, mut held, mut bits) = (vec![0xF0], 0u32, 0);
    for &byte in from {
        held |= (byte as u32) << bits;
        bits += 8;
        while bits >= 7 {
            out.push((held & 127) as u8);
            held >>= 7;
            bits -= 7;
        }
    }
    if bits > 0 { out.push((held & 127) as u8); }
    out.push(0xF7);
    out
}

fn from_sevens(from: &[u8]) -> Vec<u8> {
    let (mut out, mut held, mut bits) = (vec![], 0u32, 0);
    for &byte in from.get(1..from.len().saturating_sub(1)).unwrap_or(&[]) {
        held |= (byte as u32) << bits;
        bits += 7;
        if bits >= 8 {
            out.push(held as u8);
            held >>= 8;
            bits -= 8;
        }
    }
    out
}

fn message(command: u8, body: &[u8]) -> Vec<u8> {
    let sum = !body.iter().fold(0u8, |s, b| s.wrapping_add(*b));
    in_sevens(&[&[0, MAKER, command, body.len() as u8, (body.len() >> 8) as u8, 0], body, &[sum]].concat())
}

struct Request { head: Vec<u8>, at: u32, length: usize }

fn request(bytes: &[u8]) -> Option<Request> {
    if bytes.first() != Some(&0xF0) || bytes.len() < 12 { return None; }
    let d = from_sevens(bytes);
    if d.len() < 14 || d[1] != MAKER || d[2] != READ { return None; }
    let number = |part: &[u8]| part.iter().rev().fold(0u32, |v, &b| v << 8 | b as u32);
    Some(Request { head: d[7..14].to_vec(), at: number(&d[7..11]), length: number(&d[11..14]) as usize })
}

fn answer(request: &Request, stream: &[u8]) -> Vec<u8> {
    let mut body = [&[0u8][..], &request.head].concat();
    if request.at >= WORDS_FOR_THE_UPDATER_FROM { body.extend(b"success\0".iter().cycle().take(request.length)); }
    else { body.extend((0..request.length).map(|i| stream.get(request.at as usize + i).copied().unwrap_or(0xFF))); }
    message(READ, &body)
}

pub fn as_the_updater_sends_it(package: &[u8]) -> Vec<u8> {
    let blocks = fwsc::container(package).0;
    let mut out: Vec<u8> = package[..blocks * HEADER_BLOCK].chunks(HEADER_BLOCK).flat_map(|b| b[..HEADER_BLOCK - 1].to_vec()).collect();
    out.extend(&package[blocks * HEADER_BLOCK..]);
    out
}

fn pass(k: &mut Keyboard, ms: u64, seen: Seen) -> Result<(), String> {
    let until = k.microseconds() + ms * 1000;
    while k.microseconds() < until {
        let revision = k.m.soc.flash.revision;
        k.run_until(k.microseconds() + 1)?;
        if k.m.soc.flash.revision != revision { seen(k); }
    }
    Ok(())
}

fn names_heard(k: &Keyboard) -> Vec<String> {
    k.heard.iter().filter(|h| h.bytes.first() == Some(&0xF0)).map(|h| String::from_utf8_lossy(&from_sevens(&h.bytes)).replace(|c: char| !c.is_ascii_graphic(), "")).collect()
}

fn asked_who(k: &mut Keyboard, seen: Seen) -> Result<Vec<String>, String> {
    k.forget();
    k.send(&message(WHO, &[]));
    pass(k, 300, seen)?;
    Ok(names_heard(k))
}

pub fn who(k: &mut Keyboard) -> Result<Vec<String>, String> { asked_who(k, &mut |_| {}) }

fn reads(k: &Keyboard) -> bool { k.heard.iter().any(|h| request(&h.bytes).is_some()) }

fn reads_within(k: &mut Keyboard, ms: u64, seen: Seen) -> Result<bool, String> {
    for _ in 0..ms {
        if reads(k) { return Ok(true); }
        pass(k, 1, seen)?;
    }
    Ok(reads(k))
}

fn say_yes_if_it_asks(k: &mut Keyboard, seen: Seen) -> Result<(), String> {
    if reads_within(k, ASKS_BEFORE_IT_READS_MS, seen)? { return Ok(()); }
    for buttons in WAYS_TO_SAY_YES {
        for &b in buttons { k.button(b, true); }
        let read = reads_within(k, HELD_FOR_YES_MS, seen);
        for &b in buttons { k.button(b, false); }
        if read? || reads_within(k, 200, seen)? { return Ok(()); }
    }
    Ok(())
}

fn staged_loader(k: &mut Keyboard) -> Option<usize> {
    let r: Vec<u8> = (0..RECORD_BYTES).map(|i| k.m.soc.read8(RECORD_OF_THE_STAGED_LOADER + i)).collect();
    place_in(&r)
}

fn place_in(record: &[u8]) -> Option<usize> {
    let sum = fwsc::crc16(&record[2..]);
    (record[6..8] == *b"AT" && sum != 0 && record[..2] == sum.to_le_bytes()).then(|| u32::from_le_bytes([record[72], record[73], record[74], record[75]]) as usize)
}

pub fn serve(k: &mut Keyboard, stream: &[u8], seconds: u64, seen: Seen) -> Result<Served, String> { served(k, stream, seconds, seen, true) }

pub fn serve_the_started_loader(k: &mut Keyboard, stream: &[u8], seconds: u64, seen: Seen) -> Result<Served, String> { served(k, stream, seconds, seen, false) }

fn answer_what_it_asks(k: &mut Keyboard, stream: &[u8]) -> Vec<u32> {
    let asked: Vec<Request> = std::mem::take(&mut k.heard).iter().filter_map(|h| request(&h.bytes)).collect();
    for a in &asked { k.send(&answer(a, stream)); }
    asked.iter().map(|a| a.at).collect()
}

pub fn answer_until_the_reset(k: &mut Keyboard, stream: &[u8], seconds: u64) -> Result<(), String> {
    let resets = k.m.soc.resets;
    for _ in 0..seconds * 1000 {
        pass(k, 1, &mut |_| {})?;
        if k.m.soc.resets > resets { return Ok(()); }
        answer_what_it_asks(k, stream);
    }
    Err(format!("no reset in {seconds} s"))
}

fn served(k: &mut Keyboard, stream: &[u8], seconds: u64, seen: Seen, ends_when_staged: bool) -> Result<Served, String> {
    pass(k, 1500, seen)?;
    asked_who(k, seen)?;
    k.forget();
    k.send(&BEGIN);
    say_yes_if_it_asks(k, seen)?;
    let mut answered = 0;
    for _ in 0..seconds * 1000 {
        pass(k, 1, seen)?;
        if let Some(at) = staged_loader(k).filter(|_| ends_when_staged) { return Ok(Served::Staged(at)); }
        let asked = answer_what_it_asks(k, stream);
        answered += asked.len();
        if asked.contains(&FINISHED) {
            pass(k, 400, seen)?;
            return Ok(Served::Finished);
        }
    }
    Err(format!("no end after {answered} reads in {seconds} s"))
}

pub fn stream_end(flash: &[u8], at: usize) -> u32 {
    let word = |i: usize| u32::from_le_bytes([flash[i], flash[i + 1], flash[i + 2], flash[i + 3]]);
    word(at + 4).wrapping_add(word(at + 8))
}

pub fn loader_in(flash: &[u8], at: usize) -> Option<Vec<u8>> {
    let word = |i: usize| Some(u32::from_le_bytes(flash.get(i..i + 4)?.try_into().ok()?) as usize);
    let size = word(at + 0x24).filter(|s| *s <= LARGEST_LOADER)?;
    let (mut out, mut i) = (Vec::with_capacity(size), at + 0x40);
    while out.len() < size {
        let (packed, plain) = (word(i)?, word(i + 4)?);
        let start = out.len();
        unpack_block(flash.get(i + 8..i + 8 + packed)?, &mut out)?;
        if plain == 0 || out.len() - start != plain { return None; }
        i += 8 + packed;
    }
    Some(out)
}

fn unpack_block(block: &[u8], out: &mut Vec<u8>) -> Option<()> {
    fn length(block: &[u8], p: &mut usize, first: u8) -> Option<usize> {
        let mut n = first as usize;
        while n >= 15 {
            let more = *block.get(*p)?;
            *p += 1;
            n += more as usize;
            if more != 255 { break; }
        }
        Some(n)
    }
    let mut p = 0;
    while p < block.len() {
        let token = block[p];
        p += 1;
        let literals = length(block, &mut p, token >> 4)?;
        out.extend(block.get(p..p + literals)?);
        p += literals;
        if p >= block.len() { break; }
        let back = block[p] as usize | (*block.get(p + 1)? as usize) << 8;
        p += 2;
        for _ in 0..length(block, &mut p, token & 15)? + 4 {
            let from = out.len().checked_sub(back)?;
            out.push(*out.get(from)?);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_updater_says_is_read_back() {
        let plain: Vec<u8> = (0..=255).collect();
        for n in [0, 1, 6, 7, 8, 255] { assert_eq!(from_sevens(&in_sevens(&plain[..n]))[..n], plain[..n]); }
        assert!(from_sevens(&[0xF0]).is_empty());
        let asked = request(&message(READ, &[0, 0x78, 0x56, 0x34, 0x12, 5, 1, 0])).unwrap();
        assert_eq!((asked.at, asked.length), (0x1234_5678, 0x105));
        assert!(request(&message(WHO, &[0; 20])).is_none());
    }

    #[test]
    fn a_record_counts_only_once_all_of_it_is_written() {
        let mut whole = [&[0x32, 0x7D, 0x0D, 0x5A, 1, 0x5A][..], b"ATota-SMK-37 Pro_900", &[0; 54]].concat();
        whole[72..76].copy_from_slice(&0xE0000u32.to_le_bytes());
        assert_eq!(place_in(&whole), Some(0xE0000));
        for written in 0..75 { assert_eq!(place_in(&[&whole[..written], &vec![0; 80 - written][..]].concat()), None, "{written} bytes"); }
    }

    #[test]
    fn a_packed_loader_is_unpacked_and_a_damaged_one_refused() {
        let mut out = vec![];
        unpack_block(&[0x22, b'a', b'b', 2, 0, 0x10, b'c'], &mut out).unwrap();
        assert_eq!(out, b"ababababc");
        assert!(unpack_block(&[0x02, 9, 0], &mut vec![]).is_none() && loader_in(&[0xFF; 256], 0).is_none() && loader_in(&[], 64).is_none());
    }
}
