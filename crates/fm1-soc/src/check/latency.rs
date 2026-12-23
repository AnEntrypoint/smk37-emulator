use super::races::FIRST_SOFTWARE_INTERRUPT;
use crate::Periph;
use fm1_core::Cpu;

const SOURCES: usize = 128;
const CAUSES: usize = 4;
const SWITCHED_OFF: usize = 0;
const MASTER_OFF: usize = 1;
const ANOTHER_RUNS: usize = 2;
const CONSTRUCT: usize = 3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct InterruptUse {
    pub core: u8,
    pub source: u8,
    pub name: String,
    pub taken: u64,
    pub again_before_service: u64,
    pub longest_wait_us: f64,
    pub longest_at_us: u64,
    pub held_up_by: String,
}

#[derive(Clone, Copy, Default)]
struct Waiting {
    since: u64,
    held: [u64; CAUSES],
    held_from: [u32; CAUSES],
    runs: u8,
}

pub struct Wait {
    pub source: u8,
    pub ticks: u64,
    pub held_up_by: String,
}

pub struct Latency {
    waiting: Vec<Waiting>,
    pending: u128,
    served: u128,
    looked_at: [u64; 2],
    off_since: [u32; 2],
    running: [Vec<u8>; 2],
    pub uses: Vec<InterruptUse>,
    overruns: u64,
    overruns_by_source: Vec<u32>,
}

pub fn name_of(source: u8) -> String {
    match source {
        1 => "CPU exception".into(),
        3 => "OS tick".into(),
        4..=7 => format!("TIMER{}", source - 4),
        8 => "USB frame".into(),
        9 => "USB control".into(),
        11 => "audio block".into(),
        16 => "SPI1".into(),
        20 => "UART1".into(),
        24 => "ADC".into(),
        29 => "radio received".into(),
        37 => "SPI2".into(),
        45 => "radio event".into(),
        63 => "TIMER5".into(),
        FIRST_SOFTWARE_INTERRUPT..=127 => format!("software {}", source - FIRST_SOFTWARE_INTERRUPT),
        _ => format!("source {source}"),
    }
}

fn bits(mut mask: u128) -> impl Iterator<Item = u8> {
    std::iter::from_fn(move || {
        if mask == 0 { return None; }
        let bit = mask.trailing_zeros() as u8;
        mask &= mask - 1;
        Some(bit)
    })
}

impl Latency {
    pub fn new(periph: &Periph) -> Latency {
        Latency {
            waiting: vec![Waiting::default(); SOURCES],
            pending: 0,
            served: 0,
            looked_at: [0; 2],
            off_since: [0; 2],
            running: Default::default(),
            uses: vec![],
            overruns: periph.overruns,
            overruns_by_source: periph.overruns_by_source.clone(),
        }
    }

    pub fn restart(&mut self) {
        (self.pending, self.served) = (0, 0);
        self.running = Default::default();
    }

    pub fn switched_off(&mut self, core: usize, pc: u32) { self.off_since[core] = pc; }

    pub fn watch(&mut self, core: usize, cpu: &Cpu, periph: &Periph) {
        let now = periph.cycles;
        self.running[core].truncate(cpu.irq_levels.len());
        let since_last = now - std::mem::replace(&mut self.looked_at[core], now).min(now);
        if self.pending == 0 && !periph.any_pending() { return; }
        let pending = periph.pending_sources();
        for n in bits(pending & !self.pending) { self.waiting[n as usize] = Waiting { since: now, ..Waiting::default() }; }
        self.served &= pending;
        self.pending = pending;
        let (enabled, master) = cpu.globally_enabled();
        let (cause, from) = if !enabled {
            (SWITCHED_OFF, self.off_since[core])
        } else if !master {
            (MASTER_OFF, self.off_since[core])
        } else if !cpu.irq_levels.is_empty() {
            (ANOTHER_RUNS, cpu.pc)
        } else {
            (CONSTRUCT, cpu.pc)
        };
        for n in bits(pending & !self.served).filter(|&n| periph.irq_enabled(core as u32, n)) {
            let w = &mut self.waiting[n as usize];
            w.held[cause] += since_last.min(now - w.since);
            w.held_from[cause] = from;
            if cause == ANOTHER_RUNS { w.runs = self.running[core].last().copied().unwrap_or(0); }
        }
    }

    fn entry(&mut self, core: usize, source: u8) -> &mut InterruptUse {
        let at = self.uses.iter().position(|u| u.core as usize == core && u.source == source).unwrap_or_else(|| {
            self.uses.push(InterruptUse { core: core as u8, source, name: name_of(source), ..InterruptUse::default() });
            self.uses.len() - 1
        });
        &mut self.uses[at]
    }

    pub fn taken(&mut self, core: usize, source: u8, periph: &Periph, name: impl Fn(u32) -> String) -> Option<Wait> {
        self.running[core].push(source);
        self.entry(core, source).taken += 1;
        let bit = 1u128 << (source & 127);
        if self.served & bit != 0 || self.pending & bit == 0 {
            self.served |= bit;
            return None;
        }
        self.served |= bit;
        let w = self.waiting[source as usize & 127];
        let ticks = periph.cycles - w.since;
        let longest = (0..CAUSES).max_by_key(|&c| (w.held[c], std::cmp::Reverse(c))).unwrap();
        let held_up_by = match longest {
            _ if w.held[longest] == 0 => "nothing".to_string(),
            SWITCHED_OFF => format!("interrupts off since {}", name(w.held_from[SWITCHED_OFF])),
            MASTER_OFF => format!("the master enable off since {}", name(w.held_from[MASTER_OFF])),
            ANOTHER_RUNS => format!("the handler of {} at {}", name_of(w.runs), name(w.held_from[ANOTHER_RUNS])),
            _ => format!("a repeat loop, condition or instruction in progress at {}", name(w.held_from[CONSTRUCT])),
        };
        let us = ticks as f64 * 1e6 / periph.hz as f64;
        let at_us = (periph.cycles as u128 * 1_000_000 / periph.hz as u128) as u64;
        let used = self.entry(core, source);
        if us > used.longest_wait_us {
            (used.longest_wait_us, used.longest_at_us) = (us, at_us);
            used.held_up_by.clone_from(&held_up_by);
        }
        Some(Wait { source, ticks, held_up_by })
    }

    pub fn repeated(&mut self, periph: &Periph) -> Vec<(usize, u8, u32)> {
        if periph.overruns == self.overruns { return vec![]; }
        self.overruns = periph.overruns;
        let mut found = vec![];
        for n in 0..SOURCES as u8 {
            let more = periph.overruns_by_source[n as usize] - self.overruns_by_source[n as usize];
            if more == 0 { continue; }
            self.overruns_by_source[n as usize] += more;
            for core in 0..2 {
                if periph.irq_enabled(core as u32, n) {
                    self.entry(core, n).again_before_service += more as u64;
                    found.push((core, n, more));
                }
            }
        }
        found
    }

    pub fn running(&self, core: usize) -> Option<u8> { self.running[core].last().copied() }
}
