use crate::keyboard::Keyboard;

pub const SIDE: usize = 240;
const PANEL: usize = 100;

pub fn rgb(pixel: u32) -> [u8; 3] {
    let (r, g, b) = ((pixel >> 11 & 31) as u8, (pixel >> 5 & 63) as u8, (pixel & 31) as u8);
    [r << 3 | r >> 2, g << 2 | g >> 4, b << 3 | b >> 2]
}

pub fn as_seen(colour: u32) -> [u8; 3] { [16, 8, 0].map(|shift| (((colour >> shift & 255) as f32 / 255.0).sqrt() * 255.0) as u8) }

pub fn screen_rgb(k: &Keyboard) -> Vec<u8> { k.m.soc.lcd.fb.iter().take(SIDE * SIDE).flat_map(|&p| rgb(p as u32)).collect() }

pub fn screen(k: &Keyboard) -> Vec<u8> { png(SIDE, SIDE, &screen_rgb(k)) }

pub fn panel(k: &Keyboard) -> Vec<u8> {
    let height = SIDE + PANEL;
    let mut image = vec![24u8; SIDE * height * 3];
    let glass = screen_rgb(k);
    image[..glass.len()].copy_from_slice(&glass);
    for (pad, &colour) in k.pads().iter().enumerate() {
        let (row, column, seen) = ((pad < 8) as usize, pad % 8, as_seen(colour));
        for y in 0..36 {
            for x in 0..26 {
                let at = ((SIDE + 10 + row * 44 + y) * SIDE + 2 + column * 30 + x) * 3;
                image[at..at + 3].copy_from_slice(&seen);
            }
        }
    }
    png(SIDE, height, &image)
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ b as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }))
}

pub fn adler(bytes: &[u8]) -> u32 {
    let (a, b) = bytes.iter().fold((1u32, 0u32), |(a, b), &x| { let a = (a + x as u32) % 65521; (a, (b + a) % 65521) });
    b << 16 | a
}

pub fn png(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    let rows: Vec<u8> = rgb.chunks(width * 3).flat_map(|row| std::iter::once(0).chain(row.iter().copied())).collect();
    let mut packed = vec![0x78, 0x01];
    let parts = rows.chunks(0xFFFF).count();
    for (i, part) in rows.chunks(0xFFFF).enumerate() {
        packed.push((i + 1 == parts) as u8);
        packed.extend((part.len() as u16).to_le_bytes());
        packed.extend((!(part.len() as u16)).to_le_bytes());
        packed.extend(part);
    }
    packed.extend(adler(&rows).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut piece = |kind: &[u8], body: &[u8]| {
        let named = [kind, body].concat();
        out.extend((body.len() as u32).to_be_bytes());
        out.extend(&named);
        out.extend(crc(&named).to_be_bytes());
    };
    piece(b"IHDR", &[&(width as u32).to_be_bytes()[..], &(height as u32).to_be_bytes(), &[8, 2, 0, 0, 0]].concat());
    piece(b"IDAT", &packed);
    piece(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_those_of_the_standard() {
        assert_eq!(crc(b"IEND"), 0xAE42_6082);
        assert_eq!(adler(b"Wikipedia"), 0x11E6_0398);
        assert_eq!(rgb(0xFFFF), [255, 255, 255]);
    }
}
