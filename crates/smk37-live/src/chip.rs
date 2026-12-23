use fm1_core::{Bus, Cpu};
use std::collections::HashMap;

pub const HOME: u32 = 0x01C0_0000;
const SIZE: usize = 512 << 10;
const RETURNED: u32 = 0x100;
const ROOM_ABOVE_THE_STACK: u32 = 64;
const TICKS_A_MICROSECOND: f64 = 8.0 * 240.0;
const ENDLESS_AFTER: u64 = 300_000_000;
pub const REGISTERS_GIVEN: usize = 4;

struct Memory { ram: Vec<u8>, ticks: u64, trouble: Option<String> }

impl Memory {
    fn place(&mut self, at: u32, bytes: usize) -> Option<usize> {
        let i = at.wrapping_sub(HOME) as usize;
        if i + bytes <= SIZE && at as usize % bytes == 0 { return Some(i); }
        self.trouble.get_or_insert_with(|| format!("it reaches for {bytes} bytes at {at:#x}"));
        None
    }
}

impl Bus for Memory {
    fn read8(&mut self, a: u32) -> u8 { self.place(a, 1).map_or(0, |i| self.ram[i]) }
    fn read16(&mut self, a: u32) -> u16 { self.place(a, 2).map_or(0, |i| u16::from_le_bytes([self.ram[i], self.ram[i + 1]])) }
    fn read32(&mut self, a: u32) -> u32 { self.place(a, 4).map_or(0, |i| u32::from_le_bytes([self.ram[i], self.ram[i + 1], self.ram[i + 2], self.ram[i + 3]])) }
    fn fetch32(&mut self, a: u32) -> u32 {
        if a == RETURNED { return 0; }
        let Some(from) = self.place(a, 1) else { return 0 };
        (0..4).fold(0, |v, i| v | (self.ram.get(from + i).copied().unwrap_or(0) as u32) << (8 * i))
    }
    fn write8(&mut self, a: u32, v: u8) { if let Some(i) = self.place(a, 1) { self.ram[i] = v; } }
    fn write16(&mut self, a: u32, v: u16) { if let Some(i) = self.place(a, 2) { self.ram[i..i + 2].copy_from_slice(&v.to_le_bytes()); } }
    fn write32(&mut self, a: u32, v: u32) { if let Some(i) = self.place(a, 4) { self.ram[i..i + 4].copy_from_slice(&v.to_le_bytes()); } }
    fn tick(&mut self) -> bool { self.ticks += 1; false }
    fn add_ticks(&mut self, n: u64) { self.ticks += n; }
}

pub struct Names { places: Vec<(u32, String)>, found: HashMap<String, u32> }

impl Names {
    pub fn read(text: &str) -> Result<Names, String> {
        let (mut found, mut functions, mut others) = (HashMap::new(), vec![], vec![]);
        for line in text.lines() {
            let w: Vec<&str> = line.split_whitespace().collect();
            let (Some(first), Some(name)) = (w.first(), w.last()) else { continue };
            let Some(at) = u32::from_str_radix(first, 16).ok().filter(|_| w.len() > 1) else { continue };
            found.insert(name.to_string(), at);
            let list = if w.contains(&"F") { &mut functions } else { &mut others };
            if (HOME..HOME + SIZE as u32).contains(&at) { list.push((at, name.to_string())); }
        }
        if found.is_empty() { return Err("no symbols: every line starts with an address in hexadecimal and ends with a name".into()); }
        let mut places = if functions.is_empty() { others } else { functions };
        places.sort();
        Ok(Names { places, found })
    }
    pub fn address(&self, name: &str) -> Result<u32, String> { self.found.get(name).copied().ok_or_else(|| format!("no symbol {name}")) }
    pub fn around(&self, at: u32) -> (&str, u32) {
        let i = self.places.partition_point(|p| p.0 <= at);
        if i == 0 { ("?", 0) } else { (self.places[i - 1].1.as_str(), at - self.places[i - 1].0) }
    }
}

pub struct Chip { cpu: Cpu, memory: Memory, spent: Vec<u64>, times: Vec<u64> }

pub struct Spent { pub at: u32, pub ticks: u64, pub times: u64 }

impl Chip {
    pub fn with(image: &[u8]) -> Result<Chip, String> {
        if image.is_empty() || image.len() > SIZE { return Err(format!("an image has 1 to {SIZE} bytes, this one {}", image.len())); }
        let mut ram = vec![0; SIZE];
        ram[..image.len()].copy_from_slice(image);
        let mut cpu = Cpu::new(HOME);
        cpu.cost_model = true;
        Ok(Chip { cpu, memory: Memory { ram, ticks: 0, trouble: None }, spent: vec![0; SIZE / 2], times: vec![0; SIZE / 2] })
    }

    pub fn call(&mut self, entry: u32, given: &[u32], counted: bool) -> Result<f64, String> {
        self.cpu.pc = entry;
        self.cpu.rets = RETURNED;
        self.cpu.sp = HOME + SIZE as u32 - ROOM_ABOVE_THE_STACK;
        self.cpu.regs[..given.len()].copy_from_slice(given);
        let (from, mut steps) = (self.memory.ticks, 0);
        while self.cpu.pc != RETURNED {
            let (pc, was) = (self.cpu.pc, self.memory.ticks);
            self.memory.tick();
            self.cpu.step(&mut self.memory).map_err(|e| format!("at {pc:#x}: {e:?}"))?;
            if let Some(trouble) = &self.memory.trouble { return Err(format!("at {pc:#x} {trouble}")); }
            if counted {
                let i = (pc - HOME) as usize / 2;
                self.spent[i] += self.memory.ticks - was;
                self.times[i] += 1;
            }
            steps += 1;
            if steps > ENDLESS_AFTER { return Err(format!("no return after {steps} instructions, last at {pc:#x}")); }
        }
        Ok((self.memory.ticks - from) as f64 / TICKS_A_MICROSECOND)
    }

    pub fn result(&self) -> u32 { self.cpu.regs[0] }

    pub fn bytes(&self, at: u32, count: usize) -> Result<&[u8], String> {
        let from = at.wrapping_sub(HOME) as usize;
        from.checked_add(count).and_then(|end| self.memory.ram.get(from..end)).ok_or_else(|| format!("{count} bytes at {at:#x} are not in the memory"))
    }

    pub fn spent(&self) -> Vec<Spent> {
        (0..self.times.len()).filter(|&i| self.times[i] > 0).map(|i| Spent { at: HOME + 2 * i as u32, ticks: self.spent[i], times: self.times[i] }).collect()
    }
}

#[cfg(test)]
pub const ANSWERS_42: [u8; 6] = [0x40, 0xE0, 0x2A, 0x00, 0x80, 0x00];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_is_called_and_its_time_counted() {
        let mut chip = Chip::with(&ANSWERS_42).unwrap();
        let took = chip.call(HOME, &[7], true).unwrap();
        assert_eq!(chip.result(), 42);
        assert!(took > 0.0 && took < 0.1, "{took}");
        assert_eq!(chip.spent().iter().map(|s| (s.at - HOME, s.times)).collect::<Vec<_>>(), [(0, 1), (4, 1)]);
        assert!(chip.call(0x0200_0000, &[], true).is_err());
        assert!(Chip::with(&[]).is_err());
    }

    #[test]
    fn symbols_are_read_from_a_table() {
        let names = Names::read("SYMBOL TABLE:\n01c00000 g     F .text  00000004 one\n01c00010 g     F .text  00000004 two\n01c00020 g     O .bss  00000004 kept\n").unwrap();
        assert_eq!((names.address("kept").unwrap(), names.around(0x01C0_0014)), (0x01C0_0020, ("two", 4)));
        assert!(names.address("three").is_err() && Names::read("nothing here").is_err());
    }
}
