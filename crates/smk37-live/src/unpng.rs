use crate::picture::adler;

const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const LARGEST: usize = 64 << 20;
const BYTES_A_DOT: usize = 3;
const LENGTHS: [(u16, u32); 29] = [(3, 0), (4, 0), (5, 0), (6, 0), (7, 0), (8, 0), (9, 0), (10, 0), (11, 1), (13, 1), (15, 1), (17, 1), (19, 2), (23, 2), (27, 2), (31, 2), (35, 3), (43, 3), (51, 3), (59, 3), (67, 4), (83, 4), (99, 4), (115, 4), (131, 5), (163, 5), (195, 5), (227, 5), (258, 0)];
const ORDER_OF_LENGTHS: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

struct Bits<'a> { from: &'a [u8], at: usize }

impl Bits<'_> {
    fn take(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0, |v, i| {
            let bit = self.from.get(self.at / 8)? >> (self.at % 8) & 1;
            self.at += 1;
            Some(v | (bit as u32) << i)
        })
    }
}

struct Code { counts: [u16; 16], symbols: Vec<u16> }

impl Code {
    fn of(lengths: &[u8]) -> Code {
        let mut counts = [0; 16];
        for &l in lengths.iter().filter(|l| **l > 0) { counts[l as usize] += 1; }
        let mut symbols: Vec<u16> = (0..lengths.len() as u16).filter(|s| lengths[*s as usize] > 0).collect();
        symbols.sort_by_key(|s| (lengths[*s as usize], *s));
        Code { counts, symbols }
    }
    fn next(&self, bits: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for count in self.counts[1..].iter().map(|c| *c as i32) {
            code |= bits.take(1)? as i32;
            if code - count < first { return self.symbols.get((index + code - first) as usize).copied(); }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

fn described_codes(bits: &mut Bits) -> Option<(Code, Code)> {
    let (literals, distances, described) = (bits.take(5)? as usize + 257, bits.take(5)? as usize + 1, bits.take(4)? as usize + 4);
    let mut short = [0u8; 19];
    for place in &ORDER_OF_LENGTHS[..described] { short[*place] = bits.take(3)? as u8; }
    let code = Code::of(&short);
    let mut lengths: Vec<u8> = vec![];
    while lengths.len() < literals + distances {
        let (value, times) = match code.next(bits)? {
            16 => (*lengths.last()?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            length => (length as u8, 1),
        };
        lengths.extend((0..times).map(|_| value));
    }
    Some((Code::of(&lengths[..literals]), Code::of(&lengths[literals..literals + distances])))
}

fn usual_codes() -> (Code, Code) {
    let lengths: Vec<u8> = (0..288).map(|s| match s { 0..=143 => 8, 144..=255 => 9, 256..=279 => 7, _ => 8 }).collect();
    (Code::of(&lengths), Code::of(&[5; 30]))
}

fn inflated(from: &[u8], most: usize) -> Option<Vec<u8>> {
    let (mut bits, mut out) = (Bits { from, at: 0 }, vec![]);
    loop {
        let last = bits.take(1)? == 1;
        let (literals, distances) = match bits.take(2)? {
            0 => {
                bits.at = bits.at.next_multiple_of(8);
                let length = bits.take(16)?;
                if bits.take(16)? != !length & 0xFFFF { return None; }
                let start = bits.at / 8;
                out.extend(from.get(start..start + length as usize)?);
                bits.at += 8 * length as usize;
                if out.len() > most { return None; }
                if last { return Some(out); }
                continue;
            }
            1 => usual_codes(),
            2 => described_codes(&mut bits)?,
            _ => return None,
        };
        loop {
            if out.len() > most { return None; }
            match literals.next(&mut bits)? {
                literal @ 0..=255 => out.push(literal as u8),
                256 => break,
                length => {
                    let (base, more) = *LENGTHS.get(length as usize - 257)?;
                    let length = base as u32 + bits.take(more)?;
                    let far = distances.next(&mut bits)? as u32;
                    if far > 29 { return None; }
                    let more = (far / 2).saturating_sub(1);
                    let back = if far < 4 { far + 1 } else { ((2 + far % 2) << more) + 1 + bits.take(more)? };
                    for _ in 0..length { out.push(*out.get(out.len().checked_sub(back as usize)?)?); }
                }
            }
        }
        if last { return Some(out); }
    }
}

fn nearest(left: u8, up: u8, corner: u8) -> u8 {
    let (a, b, c) = (left as i32, up as i32, corner as i32);
    let far = |x: i32| (a + b - c - x).abs();
    if far(a) <= far(b) && far(a) <= far(c) { left } else if far(b) <= far(c) { up } else { corner }
}

fn plain_rows(rows: &[u8], stride: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::with_capacity(rows.len());
    for row in rows.chunks(stride + 1) {
        let above = out.len().checked_sub(stride);
        for i in 0..stride {
            let up = above.map_or(0, |at| out[at + i]);
            let left = if i >= BYTES_A_DOT { out[out.len() - BYTES_A_DOT] } else { 0 };
            let corner = if i >= BYTES_A_DOT { above.map_or(0, |at| out[at + i - BYTES_A_DOT]) } else { 0 };
            let guess = match row[0] { 0 => 0, 1 => left, 2 => up, 3 => ((left as u16 + up as u16) / 2) as u8, 4 => nearest(left, up, corner), _ => return None };
            out.push(row[i + 1].wrapping_add(guess));
        }
    }
    Some(out)
}

fn word(b: &[u8]) -> Option<usize> { Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as usize) }

pub fn read(file: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let mut rest = file.strip_prefix(SIGNATURE).ok_or("not a PNG")?;
    let (mut head, mut packed) = (None, vec![]);
    while let Some(length) = word(rest) {
        let body = rest.get(8..8 + length).ok_or("the PNG is cut short")?;
        match &rest[4..8] {
            b"IHDR" if length == 13 => head = Some((word(body).unwrap_or(0), word(&body[4..]).unwrap_or(0), &body[8..])),
            b"IDAT" => packed.extend(body),
            _ => {}
        }
        rest = rest.get(12 + length..).unwrap_or(&[]);
    }
    let (width, height, kind) = head.ok_or("the PNG has no head")?;
    if kind != [8, 2, 0, 0, 0] { return Err("this PNG cannot be read: only 8-bit RGB without interlace can".into()); }
    let size = width.checked_mul(BYTES_A_DOT).and_then(|stride| (stride + 1).checked_mul(height)).filter(|s| *s > 0 && *s <= LARGEST).ok_or("the PNG has no size that can be read")?;
    let end = packed.len().saturating_sub(4);
    let rows = packed.get(2..end).and_then(|p| inflated(p, size)).filter(|r| r.len() == size && Some(adler(r) as usize) == word(&packed[end..])).ok_or("the PNG is damaged")?;
    Ok((width, height, plain_rows(&rows, width * BYTES_A_DOT).ok_or("the PNG is damaged")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::png;

    const USUAL_CODES: &str = "89504e470d0a1a0a0000000d494844520000000900000007080200000055f9f0370000005e4944415478016360304a1171abd088eab1c95b10d0b42565da898a55777af67d5870898591d9345d04076062c603d8e42d78b0831e163cda18f81d8b9543dbcd33677bd7ae8f9f78b878e9f5f69daf679ffdbffea130a3904b192eb70000d38f22d71fe1e4170000000049454e44ae426082";
    const OWN_CODES: &str = "89504e470d0a1a0a0000000d494844520000000900000007080200000055f9f037000000a349444154780105c1214f42010046d1079791be8d4d6f2758c86c0e82c5cd592c148ac5c2c628143646b1505e79c562798562b1502c160bc562b1582c640aff00ce298afec4fb55efb1ba996f46eb8fc9ebf7eafdbffa3a6e7e5b0daea7aaaaaaaaaaaa4d000000000000807677982449922449922449aa1600000000000050746e1757e37230ab1f9eb74f2fbbc5db5ff979a87f4edbfd65e3e26ea9aaaaaaaaaa7a06d38f22d71f0573570000000049454e44ae426082";
    const COPIES: &str = "78da6360646266616563e7e0e4e2e6e1e5e3171014121611151397909492969195935750545256515553d7d0d4d2d6d1d5d33730343236313533b7b0b4b2b6b1b5b36718d53faa7f54ffa8fe21aa3f3129198c5246193465000056122788";

    fn bytes(hex: &str) -> Vec<u8> { (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect() }

    #[test]
    fn pictures_are_read_back_whichever_way_they_are_packed() {
        let dots: Vec<u8> = (0..7 * 9 * 3).map(|i| (i / 3 % 9 * 20 + i / 27 * 3 + i % 3 * 50) as u8).collect();
        for file in [png(9, 7, &dots), bytes(USUAL_CODES), bytes(OWN_CODES)] { assert_eq!(read(&file), Ok((9, 7, dots.clone()))); }
    }

    #[test]
    fn long_copies_are_followed() {
        let packed = bytes(COPIES);
        let plain = [(0..64).collect::<Vec<u8>>().repeat(20), b"abcabcabd".repeat(40)].concat();
        assert_eq!(inflated(&packed[2..packed.len() - 4], plain.len()), Some(plain));
        assert_eq!(inflated(&packed[2..packed.len() - 4], 100), None);
    }

    #[test]
    fn a_damaged_picture_is_refused() {
        let mut file = bytes(OWN_CODES);
        file[60] ^= 4;
        assert!(read(&file).is_err() && read(&bytes(OWN_CODES)[..70]).is_err() && read(b"P6").is_err());
        let mut grey = bytes(USUAL_CODES);
        grey[25] = 0;
        assert!(read(&grey).unwrap_err().contains("only 8-bit RGB"));
    }
}
