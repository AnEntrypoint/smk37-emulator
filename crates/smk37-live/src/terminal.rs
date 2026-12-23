use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub type Colour = [u8; 3];
pub const NIGHT: Colour = [16, 17, 20];
const ENTER: &str = "\x1b[?1049h\x1b[?25l\x1b[?1002h\x1b[?1006h\x1b[>11u\x1b[2J";
const LEAVE: &str = "\x1b[<u\x1b[?1006l\x1b[?1002l\x1b[?25h\x1b[0m\x1b[?1049l";
const ASK_ABILITIES: &str = "\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[?u\x1b[c";
const PATIENCE: Duration = Duration::from_millis(400);
const PICTURE_PART: usize = 4096;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press { Down, Again, Up }

#[derive(Clone, PartialEq, Debug)]
pub enum Input { Key(String, Press), Mouse { column: usize, row: usize, button: u8, down: bool, moving: bool }, Closed }

#[derive(Clone, Copy, Default)]
pub struct Abilities { pub pictures: bool, pub releases: bool }

pub struct Terminal { before: libc::termios, pub abilities: Abilities }

pub fn is_there() -> bool { unsafe { libc::isatty(0) == 1 && libc::isatty(1) == 1 } }

pub fn size() -> (usize, usize) {
    let mut size: libc::winsize = unsafe { std::mem::zeroed() };
    let answered = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut size) } == 0 && size.ws_col > 0;
    if answered { (size.ws_col as usize, size.ws_row as usize) } else { (80, 24) }
}

fn readable(ms: i32) -> bool {
    let mut door = libc::pollfd { fd: std::io::stdin().as_raw_fd(), events: libc::POLLIN, revents: 0 };
    unsafe { libc::poll(&mut door, 1, ms) > 0 }
}

pub fn say(text: &str) {
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|_| out.flush());
}

impl Terminal {
    pub fn take() -> Result<Terminal, String> {
        let mut before: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(0, &mut before) } != 0 { return Err("this is not a terminal".into()); }
        let mut raw = before;
        unsafe { libc::cfmakeraw(&mut raw); libc::tcsetattr(0, libc::TCSANOW, &raw); }
        let mut t = Terminal { before, abilities: Abilities::default() };
        t.abilities = t.ask();
        say(ENTER);
        Ok(t)
    }

    fn ask(&self) -> Abilities {
        say(ASK_ABILITIES);
        let (began, mut heard, mut part) = (Instant::now(), vec![], [0u8; 256]);
        while began.elapsed() < PATIENCE && !(heard.ends_with(b"c") && heard.windows(3).any(|w| w == b"\x1b[?")) {
            if readable(50) { if let Ok(got) = std::io::stdin().read(&mut part) { heard.extend(&part[..got]); } }
        }
        let text = String::from_utf8_lossy(&heard);
        Abilities { pictures: text.contains("i=31;OK"), releases: text.split("\x1b[?").skip(1).any(|t| t.trim_start_matches(|c: char| c.is_ascii_digit()).starts_with('u')) }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        say(LEAVE);
        unsafe { libc::tcsetattr(0, libc::TCSANOW, &self.before); }
    }
}

fn press_of(event: &str) -> Press { match event { "2" => Press::Again, "3" => Press::Up, _ => Press::Down } }

fn sequence(parameters: &str, last: u8) -> Option<Input> {
    if let Some(mouse) = parameters.strip_prefix('<') {
        let n: Vec<usize> = mouse.split(';').filter_map(|x| x.parse().ok()).collect();
        let [button, column, row] = n[..] else { return None };
        return Some(Input::Mouse { column: column.saturating_sub(1), row: row.saturating_sub(1), button: (button & 0b1100_0011) as u8, down: last == b'M', moving: button & 32 != 0 });
    }
    let fields: Vec<&str> = parameters.split(';').collect();
    let (modifiers, event) = fields.get(1).map_or(("1", "1"), |f| f.split_once(':').unwrap_or((f, "1")));
    let held = modifiers.parse::<u32>().unwrap_or(1).saturating_sub(1);
    let code = fields[0].split(':').next().unwrap_or("");
    let name = match (last, code) {
        (b'A', _) => "up".into(), (b'B', _) => "down".into(), (b'C', _) => "right".into(), (b'D', _) => "left".into(),
        (b'P', _) => "f1".into(), (b'Q', _) => "f2".into(), (b'R', _) => "f3".into(), (b'S', _) => "f4".into(),
        (b'~', n) => match n { "13" => "f3", "15" => "f5", "17" => "f6", "18" => "f7", "19" => "f8", "20" => "f9", "21" => "f10", "23" => "f11", "24" => "f12", _ => return None }.into(),
        (b'u', n) => match n.parse::<u32>().ok()? { 13 => "enter".into(), 9 => "tab".into(), 27 => "escape".into(), 32 => "space".into(), n => char::from_u32(n).filter(|c| !c.is_control())?.to_lowercase().to_string() },
        _ => return None,
    };
    Some(Input::Key(if held & 4 != 0 && last == b'u' { format!("ctrl-{name}") } else { name }, press_of(event)))
}

pub fn understand(bytes: &mut Vec<u8>) -> Vec<Input> {
    let (mut out, mut at) = (vec![], 0);
    while at < bytes.len() {
        let rest = &bytes[at..];
        if rest[0] == 0x1b && rest.len() == 1 { at += 1; out.push(Input::Key("escape".into(), Press::Down)); continue; }
        if rest[0] == 0x1b && (rest[1] == b'[' || rest[1] == b'O') {
            let Some(end) = rest[2..].iter().position(|b| (0x40..0x7F).contains(b)) else { break };
            out.extend(sequence(&String::from_utf8_lossy(&rest[2..2 + end]), rest[2 + end]));
            at += end + 3;
            continue;
        }
        if rest[0] == 0x1b && matches!(rest[1], b'_' | b'P' | b']') {
            let Some(end) = rest.windows(2).position(|w| w == b"\x1b\\") else { break };
            at += end + 2;
            continue;
        }
        let name = match rest[0] {
            b'\r' => "enter".into(), b'\t' => "tab".into(), b' ' => "space".into(),
            c @ 1..=26 => format!("ctrl-{}", (c + 96) as char),
            c @ 33..=126 => (c as char).to_lowercase().to_string(),
            _ => { at += 1; continue; }
        };
        out.push(Input::Key(name, Press::Down));
        at += 1;
    }
    bytes.drain(..at);
    out
}

pub fn listen(give: Sender<Input>) {
    std::thread::spawn(move || {
        let (mut held, mut part) = (vec![], [0u8; 1024]);
        loop {
            match std::io::stdin().read(&mut part) {
                Ok(0) | Err(_) => { let _ = give.send(Input::Closed); return; }
                Ok(got) => held.extend(&part[..got]),
            }
            for input in understand(&mut held) { if give.send(input).is_err() { return; } }
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
pub struct Cell { pub sign: char, pub ink: Colour, pub paper: Colour }
const NOTHING: Cell = Cell { sign: ' ', ink: [200; 3], paper: NIGHT };

pub struct Canvas { pub width: usize, pub height: usize, cells: Vec<Cell>, shown: Vec<Cell> }

impl Canvas {
    pub fn new(width: usize, height: usize) -> Canvas { Canvas { width, height, cells: vec![NOTHING; width * height], shown: vec![] } }
    pub fn clear(&mut self) { self.cells.fill(NOTHING); }
    pub fn put(&mut self, column: usize, row: usize, cell: Cell) { if column < self.width && row < self.height { self.cells[row * self.width + column] = cell; } }
    pub fn text(&mut self, column: usize, row: usize, text: &str, ink: Colour, paper: Colour) { for (i, sign) in text.chars().enumerate() { self.put(column + i, row, Cell { sign, ink, paper }); } }
    pub fn fill(&mut self, column: usize, row: usize, width: usize, height: usize, paper: Colour) {
        for y in 0..height { for x in 0..width { self.put(column + x, row + y, Cell { sign: ' ', ink: paper, paper }); } }
    }

    pub fn changes(&mut self) -> String {
        let (mut out, mut ink, mut paper, mut next) = (String::new(), None, None, usize::MAX);
        for (at, cell) in self.cells.iter().enumerate() {
            if self.shown.get(at) == Some(cell) { continue; }
            if at != next || at % self.width == 0 { out += &format!("\x1b[{};{}H", at / self.width + 1, at % self.width + 1); }
            if ink != Some(cell.ink) { let [r, g, b] = cell.ink; out += &format!("\x1b[38;2;{r};{g};{b}m"); ink = Some(cell.ink); }
            if paper != Some(cell.paper) { let [r, g, b] = cell.paper; out += &format!("\x1b[48;2;{r};{g};{b}m"); paper = Some(cell.paper); }
            out.push(cell.sign);
            next = at + 1;
        }
        self.shown.clone_from(&self.cells);
        out
    }

    pub fn image(&mut self, column: usize, row: usize, columns: usize, rows: usize, side: usize, rgb: &[u8]) {
        const QUARTERS: [char; 16] = [' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█'];
        let small = shrink(rgb, side, columns * 2, rows * 2);
        for y in 0..rows {
            for x in 0..columns {
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| small[(y * 2 + b) * columns * 2 + x * 2 + a]);
                let light = four.map(|c| c[0] as u32 * 3 + c[1] as u32 * 6 + c[2] as u32);
                let middle = (light.iter().max().unwrap() + light.iter().min().unwrap()) / 2;
                let bright = (0..4).filter(|&i| light[i] > middle).fold(0, |m, i| m | 1 << i);
                let mean = |wanted: bool| {
                    let these: Vec<Colour> = (0..4).filter(|i| (bright >> i & 1 == 1) == wanted).map(|i| four[i]).collect();
                    std::array::from_fn(|p| (these.iter().map(|c| c[p] as usize).sum::<usize>() / these.len().max(1)) as u8)
                };
                self.put(column + x, row + y, Cell { sign: QUARTERS[bright], ink: mean(true), paper: mean(false) });
            }
        }
    }
}

fn shrink(rgb: &[u8], side: usize, width: usize, height: usize) -> Vec<Colour> {
    let span = |i: usize, of: usize| i * side / of..((i + 1) * side / of).max(i * side / of + 1);
    (0..width * height).map(|at| {
        let (columns, rows) = (span(at % width, width), span(at / width, height));
        let (mut sum, count) = ([0usize; 3], columns.len() * rows.len());
        for y in rows { for x in columns.clone() { for (p, s) in sum.iter_mut().enumerate() { *s += rgb[(y * side + x) * 3 + p] as usize; } } }
        sum.map(|s| (s / count) as u8)
    }).collect()
}

fn base64(bytes: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    bytes.chunks(3).flat_map(|three| {
        let all = three.iter().fold(0u32, |v, b| v << 8 | *b as u32) << (8 * (3 - three.len()));
        (0..4).map(move |i| if i <= three.len() { SIGNS[(all >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
    }).collect()
}

pub fn picture(column: usize, row: usize, columns: usize, rows: usize, side: usize, rgb: &[u8]) -> String {
    let text = base64(rgb);
    let parts: Vec<&str> = text.as_bytes().chunks(PICTURE_PART).map(|c| std::str::from_utf8(c).unwrap_or("")).collect();
    let mut out = format!("\x1b[{};{}H", row + 1, column + 1);
    for (i, part) in parts.iter().enumerate() {
        let head = if i == 0 { format!("a=T,f=24,s={side},v={side},c={columns},r={rows},i=1,p=1,q=2,C=1,") } else { String::new() };
        out += &format!("\x1b_G{head}m={};{part}\x1b\\", (i + 1 < parts.len()) as u8);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(text: &str) -> Vec<Input> { understand(&mut text.as_bytes().to_vec()) }

    #[test]
    fn keys_are_understood_with_and_without_releases() {
        assert_eq!(heard("a\x1b[97;1:3u"), [Input::Key("a".into(), Press::Down), Input::Key("a".into(), Press::Up)]);
        assert_eq!(heard("\x1b[99;5u\x03"), [Input::Key("ctrl-c".into(), Press::Down), Input::Key("ctrl-c".into(), Press::Down)]);
        assert_eq!(heard("\x1bOP\x1b[15~\x1b[1;1:3A"), [Input::Key("f1".into(), Press::Down), Input::Key("f5".into(), Press::Down), Input::Key("up".into(), Press::Up)]);
    }

    #[test]
    fn the_mouse_is_counted_from_zero() {
        assert_eq!(heard("\x1b[<0;5;7M"), [Input::Mouse { column: 4, row: 6, button: 0, down: true, moving: false }]);
        assert_eq!(heard("\x1b[<65;1;1M"), [Input::Mouse { column: 0, row: 0, button: 65, down: true, moving: false }]);
    }

    #[test]
    fn half_a_sequence_waits_for_its_rest() {
        let mut bytes = b"\x1b[97;1".to_vec();
        assert!(understand(&mut bytes).is_empty());
        bytes.extend(b":1u");
        assert_eq!(understand(&mut bytes), [Input::Key("a".into(), Press::Down)]);
    }

    #[test]
    fn only_what_changed_is_drawn_again() {
        let mut c = Canvas::new(4, 1);
        c.changes();
        c.text(2, 0, "x", [1, 2, 3], NIGHT);
        assert!(c.changes().starts_with("\x1b[1;3H"));
        assert_eq!(c.changes(), "");
        assert_eq!((base64(b"Man"), base64(b"Ma"), base64(b"M")), ("TWFu".into(), "TWE=".into(), "TQ==".into()));
    }
}
