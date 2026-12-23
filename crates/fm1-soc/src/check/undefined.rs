use super::space::Space;
use super::watch::{Access, Replay, Seen};
use crate::reality::mix;
use fm1_core::shadow::{Frozen, Here, FLAGS, REGISTERS, WORDS};
use fm1_core::{Bus, Cpu};

const MAGIC_WORDS_ARE_ABOVE: u32 = 0xFFFF;

#[derive(Default)]
pub struct Verdict {
    pub address: bool,
    pub branch: bool,
    pub match_only: bool,
    pub words: [u32; WORDS],
    pub stores: Vec<u32>,
    pub from: Option<u32>,
}

pub struct Undefined {
    pub space: Space,
    pub bits: Vec<u8>,
    words: [[u32; WORDS]; 2],
    from: [[Option<u32>; WORDS]; 2],
    alive: [bool; 2],
    loads: Vec<(Access, u32)>,
    fills: Vec<(u32, bool)>,
}

impl Undefined {
    pub fn new(space: Space) -> Undefined {
        Undefined { space, bits: vec![0xFF; space.len()], words: [[0; WORDS]; 2], from: [[None; WORDS]; 2], alive: [false; 2], loads: vec![], fills: vec![] }
    }

    pub fn lose_all(&mut self) {
        self.bits.fill(0xFF);
        self.forget_registers(0);
        self.forget_registers(1);
    }

    pub fn forget_registers(&mut self, core: usize) {
        self.words[core] = [0; WORDS];
        self.alive[core] = false;
    }

    pub fn define(&mut self, address: u32, size: u32) {
        let span = self.space.span(address, size);
        self.bits[span].fill(0);
    }

    pub fn free(&mut self, from: u32, to: u32) {
        let span = self.space.span(from, to - from);
        self.bits[span].fill(0xFF);
    }

    pub fn mask(&self, address: u32, size: u32) -> u32 {
        let span = self.space.span(address, size);
        self.bits[span].iter().enumerate().fold(0, |m, (i, &b)| m | (b as u32) << (8 * i))
    }

    fn set_mask(&mut self, address: u32, size: u32, mask: u32) {
        let span = self.space.span(address, size);
        for (i, b) in self.bits[span].iter_mut().enumerate() { *b = (mask >> (8 * i)) as u8; }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn follow<B: Bus>(&mut self, core: usize, cpu: &mut Cpu, bus: &mut B, before: &Frozen, here: &Here, seen: &Seen, scanned: impl Fn(u32) -> bool) -> Option<Verdict> {
        self.loads.clear();
        let mut undefined_load = false;
        for a in seen.accesses.iter().filter(|a| !a.write) {
            let mask = if scanned(a.address) { 0 } else { self.mask(a.address, a.size) };
            undefined_load |= mask != 0;
            self.loads.push((*a, mask));
        }
        let words = &self.words[core];
        let concerned = undefined_load || self.alive[core] && {
            let touched = here.reads | here.writes;
            !here.registers_known
                || (0..REGISTERS).any(|r| touched >> r & 1 != 0 && words[r] != 0)
                || words[FLAGS] != 0 && here.uses_flags
                || (REGISTERS..WORDS).any(|w| w != FLAGS && words[w] != 0)
        };
        if !concerned {
            for a in seen.accesses.iter().filter(|a| a.write) { self.define(a.address, a.size); }
            return None;
        }
        let mut verdict = self.vary(core, cpu, bus, before, here, seen);
        verdict.from = self.loads.iter().find(|(_, mask)| *mask != 0).map(|(a, _)| a.address).or_else(|| self.origin(core, here));
        let unclear = verdict.address || verdict.branch;
        if unclear {
            for i in 0..self.loads.len() {
                let (a, mask) = self.loads[i];
                if mask != 0 { self.define(a.address, a.size); }
            }
        }
        for (a, &mask) in seen.accesses.iter().filter(|a| a.write).zip(&verdict.stores) {
            self.set_mask(a.address, a.size, if unclear { 0 } else { mask });
        }
        for w in 0..WORDS {
            let written = w >= REGISTERS || !here.registers_known || here.writes >> w & 1 != 0;
            if verdict.words[w] != 0 && (written || self.words[core][w] == 0) { self.from[core][w] = verdict.from; }
        }
        self.words[core] = verdict.words;
        if unclear {
            for r in 0..REGISTERS {
                if !here.registers_known || (here.reads | here.writes) >> r & 1 != 0 { self.words[core][r] = 0; }
            }
            for w in REGISTERS..WORDS { self.words[core][w] = 0; }
        }
        self.alive[core] = self.words[core].iter().any(|&w| w != 0);
        Some(verdict)
    }

    fn origin(&self, core: usize, here: &Here) -> Option<u32> {
        let undefined = |w: &usize| self.words[core][*w] != 0;
        let touched = (0..REGISTERS).filter(|r| !here.registers_known || here.reads >> r & 1 != 0);
        touched.chain(REGISTERS..WORDS).find(undefined).and_then(|w| self.from[core][w])
    }

    fn choose_fills<B: Bus>(&mut self, cpu: &mut Cpu, bus: &mut B, before: &Frozen, here: &Here) {
        let noise = mix(before.pc as u64, cpu.insn_count);
        let (a, b) = (noise as u32, (noise >> 32) as u32);
        self.fills.clear();
        self.fills.extend([0, !0, 0x5555_5555, 0xAAAA_AAAA, a, !a, b, !b].map(|f| (f, true)));
        let mut constants = vec![];
        cpu.constants_here(bus, &mut constants);
        constants.extend((0..REGISTERS).filter(|r| !here.registers_known || here.reads >> r & 1 != 0).map(|r| before.words[r]));
        constants.extend(self.loads.iter().filter(|(_, mask)| *mask == 0).map(|(a, _)| a.value));
        for c in constants {
            for near in [c, c.wrapping_sub(1), c.wrapping_add(1)] { self.fills.push((near, near <= MAGIC_WORDS_ARE_ABOVE)); }
        }
    }

    fn vary<B: Bus>(&mut self, core: usize, cpu: &mut Cpu, bus: &mut B, before: &Frozen, here: &Here, seen: &Seen) -> Verdict {
        let after = cpu.freeze();
        cpu.thaw(before);
        self.choose_fills(cpu, bus, before, here);
        let stores: Vec<Access> = seen.accesses.iter().filter(|a| a.write).copied().collect();
        let mut verdict = Verdict { stores: vec![0; stores.len()], ..Verdict::default() };
        let (mut by_noise, mut by_match) = (false, false);
        for &(fill, common) in &self.fills {
            cpu.thaw(before);
            let undefined = &self.words[core];
            cpu.set_words(&std::array::from_fn(|i| before.words[i] & !undefined[i] | fill & undefined[i]));
            let mut replay = Replay { code: &mut *bus, loads: &self.loads, fill, next: 0, strayed: false, granted: seen.lock.is_none_or(|l| l.1), stores: vec![] };
            if cpu.step_whole(&mut replay).is_err() { continue; }
            verdict.address |= replay.strayed || cpu.sp != after.sp || replay.stores.len() != stores.len();
            for (i, (other, was)) in replay.stores.iter().zip(&stores).enumerate() {
                verdict.address |= other.address != was.address || other.size != was.size;
                verdict.stores[i] |= other.value ^ was.value;
            }
            if cpu.pc != after.pc {
                by_noise |= common;
                by_match |= !common;
            }
            for (sum, (other, was)) in verdict.words.iter_mut().zip(cpu.words().iter().zip(&after.words)) { *sum |= other ^ was; }
        }
        cpu.thaw(&after);
        verdict.branch = by_noise || by_match;
        verdict.match_only = by_match && !by_noise;
        verdict
    }
}
