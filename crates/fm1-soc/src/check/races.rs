use super::space::Space;
use super::Kind;
use fm1_core::shadow::Here;

const SOFTWARE_LATCH_SET: u32 = 0x1EEF1A0;
const CORE_CONTROL: [u32; 2] = [0x1EEE000, 0x1EEE004];
const PAUSE: u32 = 4;
const RUN: u32 = 8;
pub const FIRST_SOFTWARE_INTERRUPT: u8 = 120;
const SAME_RECORD_WITHIN: u32 = 32;

#[derive(Clone, Copy, Default)]
struct Origin {
    address: u32,
    unseen: bool,
    open: bool,
    pc: u32,
}

#[derive(Clone, Copy)]
struct Clash {
    level: u8,
    pc: u32,
}

#[derive(Clone, Copy)]
struct UnseenRead {
    activation: u64,
    address: u32,
    object: Option<usize>,
}

pub struct Unit<'a> {
    pub core: usize,
    pub pc: u32,
    pub here: &'a Here,
    pub level: u8,
    pub open: bool,
    pub activation: u64,
}

pub struct Trouble {
    pub kind: Kind,
    pub address: u32,
    pub other_pc: u32,
    pub text: String,
}

pub struct Races {
    space: Space,
    both_run: bool,
    clock: [[u64; 2]; 2],
    hardware_lock: [u64; 2],
    byte_locks: Vec<(u32, [u64; 2])>,
    latches: [[u64; 2]; 8],
    written: Vec<u64>,
    read: [Vec<u64>; 2],
    written_from: Vec<u32>,
    read_from: [Vec<u32>; 2],
    origins: [[Origin; 16]; 2],
    last_unseen: [Option<UnseenRead>; 2],
    handler_writes: [Vec<u8>; 2],
    handler_writes_from: [Vec<u32>; 2],
    open_changes: [std::collections::HashMap<usize, Clash>; 2],
}

impl Races {
    pub fn new(space: Space) -> Races {
        let bytes = space.len();
        Races {
            space,
            both_run: false,
            clock: [[1, 0], [0, 1]],
            hardware_lock: [0; 2],
            byte_locks: vec![],
            latches: [[0; 2]; 8],
            written: vec![0; bytes],
            read: [vec![0; bytes], vec![0; bytes]],
            written_from: vec![0; bytes],
            read_from: [vec![0; bytes], vec![0; bytes]],
            origins: [[Origin::default(); 16]; 2],
            last_unseen: [None; 2],
            handler_writes: [vec![0; bytes], vec![0; bytes]],
            handler_writes_from: [vec![0; bytes], vec![0; bytes]],
            open_changes: Default::default(),
        }
    }

    pub fn restart(&mut self) { *self = Races::new(self.space); }

    pub fn second_core_starts(&mut self) {
        self.both_run = true;
        self.clock[1][0] = self.clock[0][0];
        self.clock[0][0] += 1;
        self.origins[1] = [Origin::default(); 16];
    }

    fn release(&mut self, core: usize) -> [u64; 2] {
        let seen = self.clock[core];
        self.clock[core][core] += 1;
        seen
    }

    fn acquire(&mut self, core: usize, seen: [u64; 2]) {
        for (mine, theirs) in self.clock[core].iter_mut().zip(seen) { *mine = (*mine).max(theirs); }
    }

    pub fn hardware_lock(&mut self, core: usize, set: bool, granted: bool) {
        match (set, granted) {
            (true, true) => self.acquire(core, self.hardware_lock),
            (false, _) => self.hardware_lock = self.release(core),
            _ => {}
        }
    }

    pub fn interrupted(&mut self, core: usize, irq: u8) {
        if let Some(latch) = irq.checked_sub(FIRST_SOFTWARE_INTERRUPT) { self.acquire(core, self.latches[latch as usize & 7]); }
    }

    pub fn control(&mut self, core: usize, address: u32, value: u32) {
        if address == SOFTWARE_LATCH_SET {
            let seen = self.release(core);
            for (_, latch) in self.latches.iter_mut().enumerate().filter(|(i, _)| value >> i & 1 != 0) {
                for (kept, new) in latch.iter_mut().zip(seen) { *kept = (*kept).max(new); }
            }
        }
        if address == CORE_CONTROL[1 - core] {
            if value & PAUSE != 0 {
                let seen = self.release(1 - core);
                self.acquire(core, seen);
            } else if value & RUN != 0 {
                let seen = self.release(core);
                self.acquire(1 - core, seen);
            }
        }
    }

    pub fn byte_lock(&mut self, core: usize, address: u32, was: u32) {
        let at = match self.byte_locks.iter().position(|l| l.0 == address) {
            Some(at) => at,
            None => {
                self.byte_locks.push((address, [0; 2]));
                self.byte_locks.len() - 1
            }
        };
        if was & 4 == 0 { self.acquire(core, self.byte_locks[at].1); }
    }

    fn is_byte_lock(&self, address: u32) -> Option<usize> { self.byte_locks.iter().position(|l| l.0 == address) }

    fn unseen(&self, core: usize, spot: usize) -> bool {
        let stamp = self.written[spot];
        stamp != 0 && (stamp & 1) as usize != core && stamp >> 1 > self.clock[core][1 - core]
    }

    pub fn load(&mut self, unit: &Unit, address: u32, size: u32, private: bool, object: Option<usize>) -> Option<Trouble> {
        let Some(from) = self.space.spot(address).filter(|_| !private) else {
            self.origin_of_load(unit, Origin::default());
            return None;
        };
        let (core, other) = (unit.core, 1 - unit.core);
        let mut trouble = None;
        let mut unseen = false;
        if self.both_run && self.is_byte_lock(address).is_none() {
            let span = from..(from + size as usize).min(self.written.len());
            for spot in span.clone() { unseen |= self.unseen(core, spot); }
            if unseen {
                let newest = span.clone().map(|spot| self.written[spot]).filter(|s| (s & 1) as usize == other).max().unwrap_or(0) >> 1;
                self.clock[core][other] = self.clock[core][other].max(newest);
                let before = self.last_unseen[core].replace(UnseenRead { activation: unit.activation, address, object });
                let torn = before.is_some_and(|b| {
                    b.activation == unit.activation && b.address & !3 != address & !3
                        && if object.is_some() { b.object == object } else { b.address.abs_diff(address) <= SAME_RECORD_WITHIN }
                });
                let other_pc = self.written_from[from];
                trouble = Some(if torn {
                    Trouble { kind: Kind::SharedData, address, other_pc, text: format!("core {core} reads several words here that core {other} was still writing, nothing orders the two") }
                } else {
                    Trouble { kind: Kind::SharedFlag, address, other_pc, text: format!("core {core} reads what core {other} wrote, with no lock or interrupt between them") }
                });
            }
            let stamp = self.clock[core][core];
            self.read[core][span.clone()].fill(stamp);
            self.read_from[core][span].fill(unit.pc);
        }
        self.origin_of_load(unit, Origin { address, unseen, open: unit.open, pc: unit.pc });
        trouble
    }

    fn origin_of_load(&mut self, unit: &Unit, origin: Origin) {
        if unit.here.writes == 0 { return; }
        for (r, o) in self.origins[unit.core].iter_mut().enumerate() {
            if unit.here.writes >> r & 1 != 0 { *o = if unit.here.reads >> r & 1 == 0 { origin } else { Origin::default() }; }
        }
    }

    pub fn calculate(&mut self, unit: &Unit) {
        let origins = &mut self.origins[unit.core];
        if !unit.here.registers_known {
            *origins = [Origin::default(); 16];
            return;
        }
        if unit.here.writes == 0 { return; }
        let from = (0..16).filter(|r| unit.here.reads >> r & 1 != 0).map(|r| origins[r]).find(|o| o.address != 0).unwrap_or_default();
        for (r, o) in origins.iter_mut().enumerate() {
            if unit.here.writes >> r & 1 != 0 { *o = from; }
        }
    }

    fn changed_from(&self, unit: &Unit, address: u32, loaded_here: bool) -> Option<Origin> {
        if loaded_here { return Some(Origin { address, unseen: false, open: false, pc: unit.pc }); }
        (0..16).filter(|r| unit.here.reads >> r & 1 != 0).map(|r| self.origins[unit.core][r]).find(|o| o.address == address)
    }

    pub fn store(&mut self, unit: &Unit, address: u32, size: u32, private: bool, changes_value: bool, loaded_here: bool, unseen_here: bool) -> Vec<Trouble> {
        let Some(from) = self.space.spot(address).filter(|_| !private) else { return vec![] };
        let (core, other) = (unit.core, 1 - unit.core);
        let changed_from = self.changed_from(unit, address, loaded_here);
        let mut troubles = self.against_handlers(unit, address, from..(from + size as usize).min(self.written.len()), changed_from);
        if !self.both_run { return troubles; }
        if let Some(lock) = self.is_byte_lock(address) {
            if !unit.here.takes_byte_lock { self.byte_locks[lock].1 = self.release(core); }
            return troubles;
        }
        let span = from..(from + size as usize).min(self.written.len());
        let other_pc = self.written_from[from];
        if changed_from.is_some_and(|o| o.unseen) || loaded_here && unseen_here {
            let text = format!("both cores change this by reading and writing it back, with no lock: a change of core {other} can be lost");
            troubles.push(Trouble { kind: Kind::Race, address, other_pc, text });
        } else if changes_value && span.clone().any(|spot| self.unseen(core, spot)) {
            let text = format!("core {core} writes over a value of core {other} that it has not seen");
            troubles.push(Trouble { kind: Kind::Race, address, other_pc, text });
        } else if changes_value && span.clone().any(|spot| self.read[other][spot] > self.clock[core][other]) {
            let text = format!("core {core} writes what core {other} reads, with no lock or interrupt between them");
            troubles.push(Trouble { kind: Kind::SharedFlag, address, other_pc: self.read_from[other][from], text });
        }
        let stamp = self.clock[core][core] << 1 | core as u64;
        self.written[span.clone()].fill(stamp);
        self.written_from[span.clone()].fill(unit.pc);
        self.clock[core][core] += 1;
        troubles
    }

    fn against_handlers(&mut self, unit: &Unit, address: u32, bytes: std::ops::Range<usize>, changed_from: Option<Origin>) -> Vec<Trouble> {
        let core = unit.core;
        let text = |low: u8, high: u8| {
            let who = if low == 0 { "the main code".to_string() } else { format!("the interrupt level {}", low - 1) };
            format!("{who} of core {core} reads this and writes it back while interrupt level {high} may come between and write it too: that write is lost")
        };
        let mut troubles = vec![];
        if unit.level > 0 {
            for level in &mut self.handler_writes[core][bytes.clone()] { *level |= 1 << (unit.level - 1).min(7); }
            self.handler_writes_from[core][bytes.clone()].fill(unit.pc);
            if let Some(clash) = bytes.clone().find_map(|b| self.open_changes[core].get(&b).copied().filter(|c| c.level < unit.level)) {
                troubles.push(Trouble { kind: Kind::LostUpdate, address, other_pc: clash.pc, text: text(clash.level, unit.level - 1) });
            }
        }
        if changed_from.is_some_and(|o| o.address != 0 && o.pc != unit.pc && (o.open || unit.open)) {
            let above = |b: usize| self.handler_writes[core][b] >> unit.level.min(7);
            if let Some(byte) = bytes.clone().find(|&b| above(b) != 0) {
                let above = above(byte);
                let high = unit.level + above.trailing_zeros() as u8;
                troubles.push(Trouble { kind: Kind::LostUpdate, address, other_pc: self.handler_writes_from[core][byte], text: text(unit.level, high) });
            }
            for b in bytes { self.open_changes[core].entry(b).or_insert(Clash { level: unit.level, pc: unit.pc }); }
        }
        troubles
    }
}
