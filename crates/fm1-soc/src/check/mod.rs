mod coverage;
mod latency;
mod objects;
mod races;
mod space;
mod stacks;
mod undefined;
mod watch;
#[cfg(test)]
mod tests;

pub use latency::InterruptUse;
pub use objects::Symbol;
pub use stacks::StackUse;

use crate::machine::{cpu0_between, released_cpu1, Core1Bus, Machine, BOOT_PARAMS};
use crate::periph::VEC_BASE;
use crate::{Region, Soc, NULL_PAGE, RAM_BASE};
use coverage::Coverage;
use fm1_core::shadow::Here;
use fm1_core::Cpu;
use latency::Latency;
use objects::Objects;
use races::{Races, Unit};
use space::Space;
use stacks::Stacks;
use std::collections::HashMap;
use std::ops::Range;
use undefined::Undefined;
use watch::{Access, Reaches, Seen, Watched};

const INSTRUCTIONS_A_TURN: u32 = 32;
const DICE_AT_LEAST: u64 = 1;
const MOST_FINDINGS: usize = 4000;
const LOADED_PIECES_LIE_WITHIN: usize = 256;
const BOOT_PARAMETER_BYTES: u32 = 0x80;
const FLASH_WINDOW: Range<u32> = 0x0200_0000..0x0400_0000;
const ONE_FRAME_AT_MOST: u32 = 0x1000;
const STORE_SITES: usize = 4096;
const KNOWN_CODE: usize = 1 << 14;
const LONGEST_CORE_1_TURN: u64 = 1 << 20;
const ENABLES: [Range<u32>; 2] = [0x1EEF100..0x1EEF180, 0x1EEF300..0x1EEF380];
const REGISTER_WINDOWS: [Range<u32>; 3] = [0x1_0000..0x6_0000, 0x1EE_0000..0x1EF_0000, 0x1EF_0000..0x1F0_0000];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    UndefinedAddress,
    UndefinedBranch,
    UndefinedMatch,
    UndefinedToPeripheral,
    NullPage,
    Unmapped,
    UnknownRegister,
    Misaligned,
    WroteFlashWindow,
    WroteCode,
    WroteReadOnly,
    WroteOutside,
    IndexedOutside,
    ExecutedData,
    OutsideCodeLimits,
    IllegalInstruction,
    StackOverflow,
    Race,
    LostUpdate,
    SharedData,
    SharedFlag,
    InterruptLate,
    InterruptLost,
}

impl Kind {
    pub fn stops(self) -> bool {
        use Kind::*;
        matches!(
            self,
            UndefinedAddress | UndefinedBranch | NullPage | Unmapped | Misaligned | WroteFlashWindow | WroteCode | WroteReadOnly | WroteOutside | ExecutedData
                | OutsideCodeLimits | IllegalInstruction | StackOverflow
        )
    }
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub kind: Kind,
    pub at_us: u64,
    pub last_us: u64,
    pub core: u8,
    pub pc: u32,
    pub address: u32,
    pub text: String,
    pub stops: bool,
    pub times: u32,
}

#[derive(Clone, Debug)]
pub struct StackLimit {
    pub name: String,
    pub low: u32,
    pub high: u32,
}

#[derive(Clone, Debug)]
pub struct Checks {
    pub undefined: bool,
    pub bounds: bool,
    pub races: bool,
    pub stacks: bool,
    pub coverage: bool,
    pub interrupts: bool,
    pub symbols: Vec<Symbol>,
    pub stack_limits: Vec<StackLimit>,
    pub read_only: Vec<Range<u32>>,
    pub loaded: Vec<Range<u32>>,
    pub accepted: Vec<(Kind, Range<u32>)>,
    pub late_us: f64,
    pub stop: bool,
    pub turn: u32,
    pub uneven: Option<u64>,
    pub all_written: bool,
}

impl Default for Checks {
    fn default() -> Self {
        Checks {
            undefined: true,
            bounds: true,
            races: true,
            stacks: true,
            coverage: true,
            interrupts: true,
            symbols: vec![],
            stack_limits: vec![],
            read_only: vec![],
            loaded: vec![],
            accepted: vec![],
            late_us: 1000.0,
            stop: true,
            turn: INSTRUCTIONS_A_TURN,
            uneven: None,
            all_written: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct LastStore {
    pc: u32,
    core: usize,
    activation: u64,
    address: u32,
    stride: u32,
    object: Option<usize>,
}

pub(crate) enum End {
    Stop(String),
    Halt(String),
}

pub(crate) struct Checker {
    checks: Checks,
    objects: Objects,
    space: Space,
    undefined: Undefined,
    settled: Vec<bool>,
    races: Races,
    stacks: Stacks,
    coverage: Coverage,
    latency: Latency,
    seen: Seen,
    store_sites: Vec<LastStore>,
    read_only_used: Vec<bool>,
    highest_enabled: [u8; 2],
    findings: Vec<Finding>,
    known: HashMap<(Kind, u32), usize>,
    stop: Option<String>,
    at: [Option<u32>; 2],
    core_1_debt: u64,
    dice: u64,
    resets: u32,
    known_code: Vec<(u32, Here)>,
}

impl Machine {
    pub fn check(&mut self, checks: Checks) {
        self.cpu.jit_on = false;
        if let Some(c1) = self.cpu1.as_mut() { c1.jit_on = false; }
        for ram in [&mut self.soc.ram, &mut self.soc.ovl, &mut self.soc.sram2] { ram.log_writes(); }
        self.check = Some(Box::new(Checker::new(checks, &self.soc, self.cpu1.is_some())));
    }

    pub fn findings(&self) -> &[Finding] { self.check.as_ref().map_or(&[], |c| &c.findings) }
    pub fn stacks(&self) -> &[StackUse] { self.check.as_ref().map_or(&[], |c| &c.stacks.uses) }
    pub fn covered(&self) -> Vec<Range<u32>> { self.check.as_ref().map_or(vec![], |c| c.coverage.ranges()) }
    pub fn interrupts(&self) -> &[InterruptUse] { self.check.as_ref().map_or(&[], |c| &c.latency.uses) }

    pub(crate) fn run_checked(&mut self, n: u32) -> Result<(), String> {
        let Some(mut checker) = self.check.take() else { return Ok(()) };
        let ran = checker.run(self, n);
        self.check = Some(checker);
        match ran {
            Ok(()) => Ok(()),
            Err(End::Stop(why)) => Err(why),
            Err(End::Halt(why)) => {
                self.halt(why.clone());
                Err(why)
            }
        }
    }

    pub(crate) fn checks_lose_power(&mut self) {
        if let Some(c) = self.check.as_mut() {
            c.undefined.lose_all();
            c.know_loaded();
        }
    }
}

fn known_bytes(soc: &Soc, space: Space, undefined: &mut Undefined) {
    let mut open: Option<(usize, usize)> = None;
    let mut spans = vec![];
    for spot in 0..space.len() {
        if soc.ram_byte(space.address(spot)) == Some(0) { continue; }
        open = match open {
            Some((from, to)) if spot - to <= LOADED_PIECES_LIE_WITHIN => Some((from, spot)),
            Some(piece) => {
                spans.push(piece);
                Some((spot, spot))
            }
            None => Some((spot, spot)),
        };
    }
    spans.extend(open);
    for (from, to) in spans { undefined.bits[from..=to].fill(0); }
}

impl Checker {
    fn new(checks: Checks, soc: &Soc, both_run: bool) -> Checker {
        let space = Space::of(soc);
        let mut undefined = Undefined::new(space);
        if checks.all_written { undefined.bits.fill(0); } else { known_bytes(soc, space, &mut undefined); }
        let mut races = Races::new(space);
        if both_run { races.second_core_starts(); }
        let mut checker = Checker {
            objects: Objects::new(checks.symbols.clone()),
            read_only_used: vec![false; checks.read_only.len()],
            checks,
            space,
            undefined,
            settled: vec![false; space.len()],
            races,
            stacks: Stacks::default(),
            coverage: Coverage::new(),
            latency: Latency::new(&soc.periph),
            seen: Seen::default(),
            store_sites: vec![LastStore::default(); STORE_SITES],
            highest_enabled: [0; 2],
            findings: vec![],
            known: HashMap::new(),
            stop: None,
            at: [None; 2],
            core_1_debt: 0,
            dice: 0,
            resets: soc.resets,
            known_code: vec![(0, Here::default()); KNOWN_CODE],
        };
        checker.know_loaded();
        for core in 0..2 { checker.find_highest_enabled(core, soc); }
        checker
    }

    fn know_loaded(&mut self) {
        self.undefined.define(BOOT_PARAMS, BOOT_PARAMETER_BYTES);
        for r in &self.checks.loaded { self.undefined.define(r.start, r.end - r.start); }
    }

    fn microseconds(soc: &Soc) -> u64 { (soc.periph.cycles as u128 * 1_000_000 / soc.periph.hz as u128) as u64 }

    fn report(&mut self, soc: &Soc, kind: Kind, core: usize, pc: u32, address: u32, site: u32, text: String) {
        if self.checks.accepted.iter().any(|(k, place)| *k == kind && (place.contains(&pc) || place.contains(&address))) { return; }
        if let Some(&at) = self.known.get(&(kind, site)) {
            self.findings[at].times = self.findings[at].times.saturating_add(1);
            self.findings[at].last_us = Self::microseconds(soc);
            return;
        }
        if self.findings.len() >= MOST_FINDINGS { return; }
        let at_us = Self::microseconds(soc);
        let stops = kind.stops();
        let place = |c: usize| self.at[c].map_or("not running".to_string(), |pc| self.objects.name(pc));
        let whole = format!(
            "{kind:?} at {}.{:03} ms on core {core}: {text}; address {}; core 0 at {}, core 1 at {}",
            at_us / 1000, at_us % 1000, self.objects.name(address), place(0), place(1)
        );
        if stops && self.checks.stop && self.stop.is_none() { self.stop = Some(whole.clone()); }
        self.known.insert((kind, site), self.findings.len());
        self.findings.push(Finding { kind, at_us, last_us: at_us, core: core as u8, pc, address, text: whole, stops, times: 1 });
    }

    fn restart(&mut self, soc: &Soc) {
        self.resets = soc.resets;
        self.undefined.forget_registers(0);
        self.undefined.forget_registers(1);
        self.settled.fill(false);
        self.races.restart();
        self.stacks.restart();
        self.latency.restart();
        self.store_sites.fill(LastStore::default());
        self.read_only_used.fill(false);
        (self.at, self.core_1_debt, self.highest_enabled) = ([None; 2], 0, [0; 2]);
    }

    fn ended(&mut self) -> Result<(), End> {
        match self.stop.take() {
            Some(why) => Err(End::Stop(why)),
            None => Ok(()),
        }
    }

    fn halted(&mut self, why: String) -> End {
        End::Halt(match self.stop.take() {
            Some(first) => format!("{first}; then {why}"),
            None => why,
        })
    }

    fn run(&mut self, m: &mut Machine, n: u32) -> Result<(), End> {
        let Machine { cpu, cpu1, soc, pending_tick, .. } = m;
        soc.take_boot(cpu);
        let ram_size = soc.ram.len();
        let mut done = 0;
        while done < n {
            if soc.reset_due() {
                soc.chip_reset(cpu);
                *cpu1 = None;
            }
            if soc.resets != self.resets {
                *cpu1 = None;
                self.restart(soc);
            }
            if cpu1.is_none() {
                *cpu1 = released_cpu1(soc, ram_size);
                if let Some(c1) = cpu1.as_mut() {
                    c1.cost_model = soc.xip_cache.is_some();
                    self.races.second_core_starts();
                    self.undefined.forget_registers(1);
                    self.stacks.core_restarts(1);
                }
            }
            soc.cpu1_running = cpu1.is_some();
            let from = soc.periph.cycles;
            let turn = self.next_turn();
            done += self.core_0_turn(cpu, soc, pending_tick, (n - done).min(turn))?;
            if soc.reset_due() { continue; }
            let passed = soc.periph.cycles - from;
            if let Some(c1) = cpu1.as_mut() { self.core_1_turn(c1, soc, passed)?; }
        }
        Ok(())
    }

    fn next_turn(&mut self) -> u32 {
        let most = self.checks.turn.max(1);
        let Some(seed) = self.checks.uneven else { return most };
        if self.dice == 0 { self.dice = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).max(DICE_AT_LEAST); }
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        1 + (self.dice >> 32) as u32 % most
    }

    fn core_0_turn(&mut self, cpu: &mut Cpu, soc: &mut Soc, pending_tick: &mut bool, most: u32) -> Result<u32, End> {
        let mut ran = 0;
        while ran < most {
            if soc.core_paused(0) {
                soc.advance((most - ran) as u64);
                return Ok(most);
            }
            if std::mem::take(pending_tick) || soc.periph.tick() { soc.advance(0); }
            if soc.reset_due() { return Ok(ran + 1); }
            let depth = cpu.irq_levels.len();
            let next = if soc.periph.any_pending() { soc.pending_irq() } else { None };
            self.watch_interrupts(0, cpu, soc);
            let back = cpu.pc;
            cpu0_between(cpu, soc);
            if let Some((source, level)) = next.filter(|_| cpu.irq_levels.len() > depth) { self.interrupted(0, cpu, soc, back, source, level); }
            let outside = cpu.pc_enter(cpu.pc).1;
            let pc = cpu.pc;
            ran += self.unit(0, cpu, soc)?;
            if outside {
                soc.guard_trip(12);
                self.report(soc, Kind::OutsideCodeLimits, 0, pc, pc, pc, "code runs outside the limits the firmware set".into());
            }
            self.ended()?;
            if soc.waits[0].take().is_some() || soc.cpu1_release { return Ok(ran); }
        }
        Ok(ran)
    }

    fn core_1_turn(&mut self, c1: &mut Cpu, soc: &mut Soc, ticks: u64) -> Result<(), End> {
        if soc.core_paused(1) || soc.reset_due() || soc.cpu1_fault.is_some() { return Ok(()); }
        self.watch_interrupts(1, c1, soc);
        if soc.cpu1_idle {
            if !(soc.periph.any_pending() && soc.pending_irq_for(1).is_some()) { return Ok(()); }
            soc.cpu1_idle = false;
        }
        let began = (c1.pc, c1.regs, c1.sp);
        let owed = self.core_1_debt.min(ticks);
        self.core_1_debt -= owed;
        let (due, mut spent) = ((ticks - owed).min(LONGEST_CORE_1_TURN), 0);
        while spent < due {
            let next = if soc.periph.any_pending() { soc.pending_irq_for(1) } else { None };
            if let Some((source, level)) = next.filter(|&(_, level)| c1.irq_ready(level)) {
                let handler = fm1_core::Bus::read32(soc, VEC_BASE + 4 * source as u32);
                let back = c1.pc;
                c1.interrupt(handler, level);
                if source == 1 { soc.periph.exc_pending_on_core_1 = false; }
                self.interrupted(1, c1, soc, back, source, level);
            }
            soc.core1_charging = true;
            let mut bus = Core1Bus { soc: &mut *soc, budget: u64::MAX, until: None, spent: 0 };
            fm1_core::Bus::tick(&mut bus);
            let ran = self.unit(1, c1, &mut bus);
            spent += bus.spent + std::mem::take(&mut bus.soc.core1_ticks);
            soc.core1_charging = false;
            let fault = match ran {
                Err(End::Halt(why)) => Some(why),
                Err(stop) => return Err(stop),
                Ok(_) => None,
            };
            if let Some(why) = fault {
                if !soc.cpu1_survives { return Err(End::Halt(why)); }
                soc.cpu1_fault = Some(why);
                if soc.lock_owner == Some(1) { soc.lock_owner = None; }
                soc.waits = [None; 2];
                return Ok(());
            }
            self.ended()?;
            let polls = std::mem::take(&mut soc.periph.core1_polls);
            let same = c1.pc == began.0 && c1.sp == began.2 && c1.regs == began.1;
            if soc.waits[1].take().is_some() || soc.reset_due() || soc.cpu1_idle || polls || same { return Ok(()); }
        }
        self.core_1_debt += spent - due;
        Ok(())
    }

    fn watch_interrupts(&mut self, core: usize, cpu: &Cpu, soc: &Soc) {
        if !self.checks.interrupts { return; }
        self.latency.watch(core, cpu, &soc.periph);
        for (core, source, more) in self.latency.repeated(&soc.periph) {
            if source >= races::FIRST_SOFTWARE_INTERRUPT { continue; }
            let running = self.latency.running(core).map_or("no handler runs".to_string(), |r| format!("the handler of {} runs", latency::name_of(r)));
            let text = format!("{} came {more} time(s) more before core {core} served it; {running}", latency::name_of(source));
            self.report(soc, Kind::InterruptLost, core, cpu.pc, 0, source as u32, text);
        }
    }

    fn interrupted(&mut self, core: usize, cpu: &Cpu, soc: &Soc, back: u32, source: u8, level: u8) {
        self.stacks.interrupted(core, cpu, back, level);
        self.races.interrupted(core, source);
        if !self.checks.interrupts { return; }
        let objects = &self.objects;
        let wait = self.latency.taken(core, source, &soc.periph, |pc| objects.name(pc));
        if let Some(wait) = wait {
            let us = wait.ticks as f64 * 1e6 / soc.periph.hz as f64;
            if us > self.checks.late_us {
                let text = format!("{} waited {us:.0} us for core {core}; held up by {}", latency::name_of(wait.source), wait.held_up_by);
                self.report(soc, Kind::InterruptLate, core, back, 0, source as u32, text);
            }
        }
    }

    fn unit<B: Reaches>(&mut self, core: usize, cpu: &mut Cpu, bus: &mut B) -> Result<u32, End> {
        let pc = cpu.pc;
        self.at[core] = Some(pc);
        self.place_of_code(core, pc, bus.soc());
        let place = (pc >> 1) as usize % KNOWN_CODE;
        let here = match self.known_code[place] {
            (known, here) if known == pc && FLASH_WINDOW.contains(&pc) => here,
            _ => match cpu.here(bus) {
                Ok(here) => here,
                Err(e) => return Err(self.halted(format!("core {core}: {e:?} at pc {pc:#010x}"))),
            },
        };
        self.known_code[place] = (pc, here);
        let before = cpu.freeze();
        let was_enabled = cpu.globally_enabled();        let open = cpu.interrupts_open();
        let level = cpu.irq_levels.last().map_or(0, |l| l + 1);
        let mut seen = std::mem::take(&mut self.seen);
        seen.clear();
        let steps = match cpu.step_whole(&mut Watched { inner: &mut *bus, seen: &mut seen }) {
            Ok(steps) => steps,
            Err(e) => return Err(self.halted(format!("core {core}: {e:?} at pc {:#010x}", cpu.pc))),
        };
        if self.checks.coverage { self.coverage.executed(pc, here.bytes); }
        let is_enabled = cpu.globally_enabled();
        if is_enabled != was_enabled && !(is_enabled.0 && is_enabled.1) { self.latency.switched_off(core, pc); }
        let soc = bus.soc();
        if seen.illegal {
            self.report(soc, Kind::IllegalInstruction, core, pc, pc, pc, "the chip raises its illegal-instruction exception on this word".into());
        }
        self.note_transfers(soc, &seen);
        for a in &seen.accesses { self.place_of_access(core, pc, *a, soc); }
        let at_us = Self::microseconds(soc);
        let deeper = self.stacks.moved(core, cpu, &before, here.bytes, here.calls, at_us);
        if let Some((from, sp)) = deeper.filter(|_| self.checks.stacks) { self.stack_grew(core, pc, from, sp, soc); }
        if self.checks.bounds { self.step_outside(core, pc, &before.words, &here, &seen, soc); }
        for a in &seen.accesses {
            let span = self.space.span(a.address, a.size);
            self.settled[span].fill(true);
        }
        if self.checks.undefined {
            let stacks = &self.stacks;
            let current = [before.sp.min(cpu.sp), cpu.usp];
            let verdict = self.undefined.follow(core, cpu, bus, &before, &here, &seen, |a| stacks.is_unused_part(a, current));
            let soc = bus.soc();
            if let Some(v) = verdict { self.judge(core, pc, v, &seen, soc); }
            if cpu.sp > before.sp && cpu.sp - before.sp <= ONE_FRAME_AT_MOST && cpu.user == before.user && cpu.irq_levels.len() == before.depth {
                self.undefined.free(before.sp, cpu.sp);
            }
        }
        if self.checks.races {
            let unit = Unit { core, pc, here: &here, level, open: open && self.highest_enabled[core] > level, activation: self.stacks.activation(core) };
            self.order(&unit, before.sp.min(cpu.sp), &seen, bus.soc());
        }
        self.seen = seen;
        Ok(steps)
    }

    fn note_transfers(&mut self, soc: &mut Soc, seen: &Seen) {
        let own = |address: u32, size: u32| seen.accesses.iter().any(|a| a.write && address < a.end() && a.address < address.wrapping_add(size));
        for (ram, base) in [(&mut soc.ram, RAM_BASE), (&mut soc.ovl, crate::OVL_BASE), (&mut soc.sram2, crate::SRAM2_BASE)] {
            for (offset, size) in ram.logged().filter(|&(offset, size)| !own(base + offset, size)) {
                let address = base + offset;
                self.undefined.define(address, size);
                let span = self.space.span(address, size);
                self.settled[span].fill(true);
            }
        }
    }

    fn place_of_code(&mut self, core: usize, pc: u32, soc: &Soc) {
        let what = match soc.region(pc) {
            Region::Xip | Region::XipFlash | Region::Ram | Region::Ovl | Region::Sram2 => match self.objects.holding(pc).map(|o| self.objects.get(o)) {
                Some(s) if !s.is_code => Some("runs into data"),
                _ if self.checks.undefined && self.undefined.mask(pc, 2) != 0 => Some("runs into memory nothing was ever written to"),
                _ => None,
            },
            _ => Some("runs where there is no memory"),
        };
        if let Some(what) = what { self.report(soc, Kind::ExecutedData, core, pc, pc, pc & !0xFF, format!("the program {what}")); }
        for (range, used) in self.checks.read_only.iter().zip(&mut self.read_only_used) { *used |= range.contains(&pc); }
    }

    fn place_of_access(&mut self, core: usize, pc: u32, a: Access, soc: &Soc) {
        let does = if a.write { "writes" } else { "reads" };
        let region = soc.region(a.address);
        if a.address < NULL_PAGE {
            return self.report(soc, Kind::NullPage, core, pc, a.address, pc, format!("{does} through a null pointer"));
        }
        if region == Region::Unknown {
            if REGISTER_WINDOWS.iter().any(|w| w.contains(&a.address)) {
                return self.report(soc, Kind::UnknownRegister, core, pc, a.address, a.address, format!("{does} a register the emulator does not know"));
            }
            return self.report(soc, Kind::Unmapped, core, pc, a.address, pc, format!("{does} where there is nothing"));
        }
        if a.address & (a.size - 1) != 0 && !matches!(region, Region::Xip | Region::XipFlash) {
            self.report(soc, Kind::Misaligned, core, pc, a.address, pc, format!("{does} {} bytes at an address that is not a multiple of {}", a.size, a.size));
        }
        if !a.write {
            for (range, used) in self.checks.read_only.iter().zip(&mut self.read_only_used) { *used |= range.contains(&a.address); }
            return;
        }
        if matches!(region, Region::Xip | Region::XipFlash) {
            return self.report(soc, Kind::WroteFlashWindow, core, pc, a.address, pc, "writes into the flash window, which cannot be written so".into());
        }
        if self.objects.holding(a.address).is_some_and(|o| self.objects.get(o).is_code) && self.coverage.was_executed(a.address) {
            self.report(soc, Kind::WroteCode, core, pc, a.address, pc, "writes over code that has run".into());
        }
        if self.checks.read_only.iter().zip(&self.read_only_used).any(|(range, &used)| used && range.contains(&a.address)) {
            self.report(soc, Kind::WroteReadOnly, core, pc, a.address, pc, "writes over constants already in use".into());
        }
        if let Some(bank) = ENABLES.iter().position(|b| b.contains(&a.address)) { self.find_highest_enabled(bank, soc); }
    }

    fn find_highest_enabled(&mut self, core: usize, soc: &Soc) {
        self.highest_enabled[core] = (0..128).filter(|&n| soc.periph.irq_enabled(core as u32, n)).map(|n| soc.periph.irq_priority(core as u32, n) + 1).max().unwrap_or(0);
    }

    fn stack_grew(&mut self, core: usize, pc: u32, from: u32, sp: u32, soc: &Soc) {
        let limit = self.checks.stack_limits.iter().find(|l| l.low < from && from <= l.high).filter(|l| sp < l.low);
        let ran_into = self.objects.holding(sp).filter(|&o| !self.objects.get(o).is_code && Some(o) != self.objects.holding(from - 1) && Some(o) != self.objects.holding(from));
        let text = match (limit, ran_into) {
            (Some(l), _) => format!("the stack {} ends at {:#010x} and sp is {:#x} bytes below", l.name, l.low, l.low - sp),
            (None, Some(o)) => format!("the stack that began at {} has grown into {}", self.objects.name(from), self.objects.get(o).name),
            _ => return,
        };
        self.report(soc, Kind::StackOverflow, core, pc, sp, from, text);
    }

    fn step_outside(&mut self, core: usize, pc: u32, registers: &[u32], here: &Here, seen: &Seen, soc: &Soc) {
        if self.objects.is_empty() { return; }
        let mut stores = seen.accesses.iter().filter(|a| a.write);
        let Some(first) = stores.next() else { return };
        let (mut low, mut high) = (first.address, first.end());
        for a in stores {
            if a.address != high && a.end() != low { return; }
            (low, high) = (low.min(a.address), high.max(a.end()));
        }
        let size = high - low;
        let Some(spot) = self.space.spot(low) else { return };
        let object = self.objects.holding(low);
        if let Some(base) = here.indexed_store_from.map(|b| registers[b as usize]) {
            let meant = self.objects.holding(base).filter(|&o| self.objects.get(o).address == base && !self.objects.get(o).is_code);
            if let Some(o) = meant.filter(|&o| object != Some(o)) {
                let text = format!("the index leads out of {} ({} bytes), into {}", self.objects.get(o).name, self.objects.get(o).size, self.objects.name(low));
                self.report(soc, Kind::IndexedOutside, core, pc, low, pc, text);
            }
        }
        let activation = self.stacks.activation(core);
        let site = (pc >> 1) as usize % STORE_SITES;
        let last = self.store_sites[site];
        let stride = low.wrapping_sub(last.address);
        self.store_sites[site] = LastStore { pc, core, activation, address: low, stride, object };
        let goes_on = last.pc == pc && last.core == core && last.activation == activation
            && (stride == size || stride == size.wrapping_neg() || stride != 0 && stride == last.stride);
        if !goes_on || last.object == object { return; }
        let Some(left) = last.object else { return };
        let in_use = self.settled[spot..(spot + size as usize).min(self.settled.len())].iter().all(|&s| s);
        if self.objects.get(left).is_code || !in_use { return; }
        let text = format!("steps out of {} ({} bytes) and over {}", self.objects.get(left).name, self.objects.get(left).size, self.objects.name(low));
        self.report(soc, Kind::WroteOutside, core, pc, low, pc, text);
    }

    fn judge(&mut self, core: usize, pc: u32, verdict: undefined::Verdict, seen: &Seen, soc: &Soc) {
        let source = verdict.from.unwrap_or(pc);
        if verdict.address {
            self.report(soc, Kind::UndefinedAddress, core, pc, source, pc, "an address depends on memory never written since power came on, or on a dead stack frame".into());
        }
        if verdict.match_only {
            self.report(soc, Kind::UndefinedMatch, core, pc, source, pc, "memory never written since power came on is compared with one particular value".into());
        } else if verdict.branch {
            self.report(soc, Kind::UndefinedBranch, core, pc, source, pc, "the way the program goes depends on memory never written since power came on, or on a dead stack frame".into());
        }
        for (a, _) in seen.accesses.iter().filter(|a| a.write).zip(&verdict.stores).filter(|(_, &mask)| mask != 0) {
            if self.space.spot(a.address).is_none() {
                self.report(soc, Kind::UndefinedToPeripheral, core, pc, a.address, pc, "a peripheral is given a value that was never set".into());
            }
        }
    }

    fn order(&mut self, unit: &Unit, sp: u32, seen: &Seen, soc: &Soc) {
        let core = unit.core;
        if let Some((set, granted)) = seen.lock { self.races.hardware_lock(core, set, granted); }
        let top = self.stacks.top(core, sp);
        let private = |a: u32| a >= sp && a < top;
        let mut loads = 0;
        let mut unseen_from = None;
        let mut troubles = vec![];
        for a in &seen.accesses {
            if !a.write {
                loads += 1;
                if unit.here.takes_byte_lock {
                    self.races.byte_lock(core, a.address, a.value);
                    continue;
                }
                let trouble = self.races.load(unit, a.address, a.size, private(a.address), self.objects.holding(a.address));
                if trouble.is_some() { unseen_from = Some(a.address); }
                troubles.extend(trouble);
                continue;
            }
            self.races.control(core, a.address, a.value);
            let loaded = seen.accesses.iter().find(|l| !l.write && l.address == a.address);
            let changes = loaded.is_none_or(|l| l.value != a.value);
            troubles.extend(self.races.store(unit, a.address, a.size, private(a.address), changes, loaded.is_some(), unseen_from == Some(a.address)));
        }
        if loads == 0 { self.races.calculate(unit); }
        for t in troubles {
            let site = match t.kind {
                Kind::SharedFlag | Kind::SharedData => self.objects.holding(t.address).map_or(t.address & !3, |o| self.objects.get(o).address),
                _ => unit.pc,
            };
            let text = format!("{}; the other access is at {}", t.text, self.objects.name(t.other_pc));
            self.report(soc, t.kind, core, unit.pc, t.address, site, text);
        }
    }
}
