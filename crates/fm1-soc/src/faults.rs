use crate::machine::Machine;
use crate::reality::{mix, Reality};
use crate::spiflash::{Failure, FlashTimes};
use crate::Soc;
use std::fmt;
use std::ops::Range;

const LOOK_WHILE_ARMED: u32 = 64;
const LOOK_AT_LEAST_EVERY: u32 = 1 << 20;
const WHOLE: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    PowerCut,
    PowerCutInFlash,
    RadioLoss,
    KeyBounce,
    AnalogNoise,
    SlowFlash,
    FailedFlash,
}

impl FaultKind {
    pub const ALL: [FaultKind; 7] = [
        FaultKind::PowerCut, FaultKind::PowerCutInFlash, FaultKind::RadioLoss, FaultKind::KeyBounce, FaultKind::AnalogNoise, FaultKind::SlowFlash,
        FaultKind::FailedFlash,
    ];
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    PowerCut,
    PowerCutInFlash { done_permille: usize },
    RadioLoss { for_us: u64, loss: f64 },
    KeyBounce { for_us: u64, bounce_us: u32 },
    AnalogNoise { for_us: u64, counts: u16 },
    SlowFlash { for_us: u64, times: FlashTimes },
    FailedFlash { failure: Failure },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub at_us: u64,
    pub fault: Fault,
}

#[derive(Clone, Copy)]
struct Healthy {
    loss: f64,
    reality: Reality,
    times: Option<FlashTimes>,
}

#[derive(Clone, Copy, Default)]
struct Until {
    radio: Option<u64>,
    bounce: Option<u64>,
    noise: Option<u64>,
    flash: Option<u64>,
}

#[derive(Clone)]
pub struct Faults {
    seed: u64,
    planned: Vec<Planned>,
    next: usize,
    healthy: Option<Healthy>,
    until: Until,
    armed: Option<(u64, usize)>,
    happened: Vec<(u64, String)>,
}

struct Dice {
    seed: u64,
    thrown: u64,
}

impl Dice {
    fn up_to(&mut self, range: Range<u64>) -> u64 {
        self.thrown += 1;
        range.start + mix(self.seed, self.thrown) % (range.end - range.start).max(1)
    }
}

impl Faults {
    pub fn from_seed(seed: u64, kinds: &[FaultKind], window_us: Range<u64>) -> Faults {
        let mut dice = Dice { seed, thrown: 0 };
        let mut planned = vec![];
        for &kind in kinds {
            let times = if matches!(kind, FaultKind::PowerCut | FaultKind::PowerCutInFlash) { 1 } else { dice.up_to(1..4) };
            for _ in 0..times {
                let at_us = dice.up_to(window_us.clone());
                let fault = match kind {
                    FaultKind::PowerCut => Fault::PowerCut,
                    FaultKind::PowerCutInFlash => Fault::PowerCutInFlash { done_permille: dice.up_to(1..WHOLE as u64) as usize },
                    FaultKind::RadioLoss => Fault::RadioLoss { for_us: dice.up_to(20_000..3_000_000), loss: [1.0, 0.5, 0.2][dice.up_to(0..3) as usize] },
                    FaultKind::KeyBounce => Fault::KeyBounce { for_us: dice.up_to(100_000..2_000_000), bounce_us: dice.up_to(500..8_000) as u32 },
                    FaultKind::AnalogNoise => Fault::AnalogNoise { for_us: dice.up_to(100_000..2_000_000), counts: dice.up_to(3..40) as u16 },
                    FaultKind::SlowFlash => {
                        let slower = dice.up_to(2..7);
                        let t = FlashTimes::TYPICAL;
                        let times = FlashTimes { page_us: t.page_us * slower, sector_us: t.sector_us * slower, block_us: t.block_us * slower };
                        Fault::SlowFlash { for_us: dice.up_to(200_000..5_000_000), times }
                    }
                    FaultKind::FailedFlash => Fault::FailedFlash { failure: [Failure::NothingDone, Failure::HalfDone][dice.up_to(0..2) as usize] },
                };
                planned.push(Planned { at_us, fault });
            }
        }
        planned.sort_by_key(|p| p.at_us);
        Faults { seed, planned, next: 0, healthy: None, until: Until::default(), armed: None, happened: vec![] }
    }

    pub fn planned(&self) -> &[Planned] { &self.planned }
    pub fn happened(&self) -> &[(u64, String)] { &self.happened }

    pub fn apply(self, m: &mut Machine) {
        m.soc.flash.remembers = true;
        m.faults = Some(Box::new(self));
    }

    fn attend(&mut self, m: &mut Machine) -> u32 {
        m.soc.take_boot(&m.cpu);
        let now = m.soc.periph.cycles;
        let hz = m.soc.periph.hz;
        let ticks = |us: u64| (us as u128 * hz as u128).div_ceil(1_000_000) as u64;
        let healthy = *self.healthy.get_or_insert_with(|| Healthy { loss: m.soc.radio.central.loss, reality: m.soc.periph.smk.reality, times: m.soc.flash.times });
        self.heal(&mut m.soc, healthy, now);
        while let Some(p) = self.planned.get(self.next).filter(|p| ticks(p.at_us) <= now).cloned() {
            self.next += 1;
            if !matches!(p.fault, Fault::PowerCutInFlash { .. }) { self.happened.push((microseconds(&m.soc), p.fault.to_string())); }
            let end = |us: u64| Some(now + ticks(us));
            match p.fault {
                Fault::PowerCut => {
                    let done = m.soc.flash.under_way.as_ref().filter(|op| now < op.ends).map_or(WHOLE, |op| ((now - op.began) * WHOLE as u64 / (op.ends - op.began)) as usize);
                    self.cut_power(m, done);
                }
                Fault::PowerCutInFlash { done_permille } => self.armed = Some((now, done_permille)),
                Fault::RadioLoss { for_us, loss } => {
                    self.until.radio = self.until.radio.max(end(for_us));
                    m.soc.radio.central.loss = loss;
                }
                Fault::KeyBounce { for_us, bounce_us } => {
                    self.until.bounce = self.until.bounce.max(end(for_us));
                    let worse = Reality { bounce_us, ..m.soc.periph.smk.reality };
                    m.soc.periph.smk.set_reality(worse, hz);
                }
                Fault::AnalogNoise { for_us, counts } => {
                    self.until.noise = self.until.noise.max(end(for_us));
                    let worse = Reality { noise: counts, ..m.soc.periph.smk.reality };
                    m.soc.periph.smk.set_reality(worse, hz);
                }
                Fault::SlowFlash { for_us, times } => {
                    self.until.flash = self.until.flash.max(end(for_us));
                    (m.soc.flash.hz, m.soc.flash.times) = (hz, Some(times));
                }
                Fault::FailedFlash { failure } => m.soc.flash.fails_next = Some(failure),
            }
        }
        self.cut_when_armed(m, now);
        let events = [self.until.radio, self.until.bounce, self.until.noise, self.until.flash, self.planned.get(self.next).map(|p| ticks(p.at_us))];
        let nearest = events.into_iter().flatten().min().unwrap_or(u64::MAX).saturating_sub(now) / m.soc.periph.cycle_ticks.max(1);
        let most = if self.armed.is_some() { LOOK_WHILE_ARMED } else { LOOK_AT_LEAST_EVERY };
        nearest.clamp(1, most as u64) as u32
    }

    fn heal(&mut self, soc: &mut Soc, healthy: Healthy, now: u64) {
        let over = |until: &mut Option<u64>| until.is_some_and(|at| at <= now) && until.take().is_some();
        if over(&mut self.until.radio) { soc.radio.central.loss = healthy.loss; }
        let mut reality = soc.periph.smk.reality;
        if over(&mut self.until.bounce) { reality.bounce_us = healthy.reality.bounce_us; }
        if over(&mut self.until.noise) { reality.noise = healthy.reality.noise; }
        if reality != soc.periph.smk.reality { soc.periph.smk.set_reality(reality, soc.periph.hz); }
        if over(&mut self.until.flash) { soc.flash.times = healthy.times; }
    }

    fn cut_when_armed(&mut self, m: &mut Machine, now: u64) {
        let Some((since, done_permille)) = self.armed else { return };
        let Some(op) = m.soc.flash.under_way.as_ref().filter(|op| op.began >= since) else { return };
        if now < op.began + (op.ends - op.began) * done_permille as u64 / WHOLE as u64 { return; }
        self.armed = None;
        self.happened.push((microseconds(&m.soc), Fault::PowerCutInFlash { done_permille }.to_string()));
        self.cut_power(m, done_permille);
    }

    fn cut_power(&mut self, m: &mut Machine, done_permille: usize) {
        let noise = mix(self.seed, m.soc.periph.cycles);
        let soc = &mut m.soc;
        soc.flash.lose_power(done_permille, |i| mix(noise, i as u64) as u8);
        soc.sync_xip();
        for (n, ram) in [&mut soc.ram, &mut soc.ovl, &mut soc.sram2].into_iter().enumerate() {
            let bytes: Vec<u8> = (0..ram.len().div_ceil(8) as u64).flat_map(|i| mix(noise ^ n as u64, i).to_le_bytes()).take(ram.len()).collect();
            ram.load(0, &bytes);
            ram.logged().for_each(drop);
        }
        soc.reset_req = Some(0);
        soc.periph.next_due = 0;
        m.checks_lose_power();
    }
}

fn microseconds(soc: &Soc) -> u64 { (soc.periph.cycles as u128 * 1_000_000 / soc.periph.hz as u128) as u64 }

impl Machine {
    pub fn faults(&self) -> Option<&Faults> { self.faults.as_deref() }

    pub(crate) fn run_with_faults(&mut self, n: u32) -> Result<(), String> {
        let mut left = n;
        while left > 0 {
            let Some(mut faults) = self.faults.take() else { return Ok(()) };
            let room = faults.attend(self).min(left);
            self.faults = Some(faults);
            self.run_piece(room)?;
            left -= room;
        }
        Ok(())
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let ms = |us: &u64| *us as f64 / 1000.0;
        match self {
            Fault::PowerCut => write!(f, "the power is cut; RAM is lost, the keyboard starts anew"),
            Fault::PowerCutInFlash { done_permille } => write!(f, "the power is cut in the next flash erase or program, with {}.{} % of it done", done_permille / 10, done_permille % 10),
            Fault::RadioLoss { for_us, loss } => write!(f, "the radio loses {:.0} % of the packets for {:.1} ms", loss * 100.0, ms(for_us)),
            Fault::KeyBounce { for_us, bounce_us } => write!(f, "contacts bounce for {bounce_us} us, during {:.1} ms", ms(for_us)),
            Fault::AnalogNoise { for_us, counts } => write!(f, "the converter's noise is {counts} counts for {:.1} ms", ms(for_us)),
            Fault::SlowFlash { for_us, times } => write!(f, "the flash takes {} us a page, {} us a sector and {} us a block for {:.1} ms", times.page_us, times.sector_us, times.block_us, ms(for_us)),
            Fault::FailedFlash { failure: Failure::NothingDone } => write!(f, "the next flash erase or program does nothing"),
            Fault::FailedFlash { failure: Failure::HalfDone } => write!(f, "the next flash erase or program does half its work"),
        }
    }
}

impl fmt::Display for Faults {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        writeln!(f, "faults from seed {:#018x}:", self.seed)?;
        for p in &self.planned { writeln!(f, "  at {}.{:03} ms {}", p.at_us / 1000, p.at_us % 1000, p.fault)?; }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Options;
    use crate::spiflash::SPI0_BASE;
    use crate::{RAM_BASE, XIP_BASE};
    use fm1_core::Bus;

    fn resting() -> Machine { Machine::from_image([0xf7, 0x9f].repeat(1 << 18), XIP_BASE, &Options::default()) }

    fn command(soc: &mut Soc, bytes: &[u8]) {
        soc.write32(0x500c0, 0);
        for &b in bytes { soc.write32(SPI0_BASE + 8, b as u32); }
        soc.write32(0x500c0, 1);
    }

    #[test]
    fn a_seed_always_gives_the_same_plan() {
        let plan = |seed| Faults::from_seed(seed, &FaultKind::ALL, 1_000..500_000);
        assert_eq!(plan(7).planned(), plan(7).planned());
        assert_ne!(plan(7).planned(), plan(8).planned());
        assert!(plan(7).planned().iter().all(|p| (1_000..500_000).contains(&p.at_us)));
        assert_eq!(plan(7).to_string().lines().count(), plan(7).planned().len() + 1);
    }

    #[test]
    fn a_power_cut_loses_ram_and_starts_the_keyboard_anew_at_the_same_moment_each_time() {
        let run = || {
            let mut m = resting();
            m.soc.write32(RAM_BASE + 0x1000, 0x1234_5678);
            Faults::from_seed(5, &[FaultKind::PowerCut], 100..200).apply(&mut m);
            m.run(60_000).unwrap();
            (m.soc.resets, m.soc.read32(RAM_BASE + 0x1000), m.cpu.pc, m.faults().unwrap().happened().to_vec())
        };
        let (resets, word, _, happened) = run();
        assert_eq!((resets, happened.len()), (1, 1));
        assert_ne!(word, 0x1234_5678);
        assert_eq!(run(), run());
    }

    #[test]
    fn a_power_cut_in_an_erase_leaves_part_of_the_sector_as_it_was() {
        let mut m = resting();
        m.soc.flash.mem[0x5000..0x6000].fill(0x5A);
        (m.soc.flash.hz, m.soc.flash.times) = (m.soc.periph.hz, Some(FlashTimes { page_us: 10, sector_us: 100, block_us: 200 }));
        Faults::from_seed(3, &[FaultKind::PowerCutInFlash], 0..1).apply(&mut m);
        m.run(500).unwrap();
        command(&mut m.soc, &[0x06]);
        command(&mut m.soc, &[0x20, 0, 0x50, 0]);
        m.run(60_000).unwrap();
        let sector = &m.soc.flash.mem[0x5000..0x6000];
        let erased = sector.iter().filter(|&&b| b == 0xFF).count();
        let left = sector.iter().filter(|&&b| b == 0x5A).count();
        assert!(erased > 0 && left > 0 && erased + left + 64 >= 0x1000, "{erased} erased, {left} left");
        assert_eq!(m.soc.resets, 1);
    }

    #[test]
    fn a_failed_erase_changes_nothing_once_and_the_next_one_works() {
        let mut m = resting();
        m.soc.flash.mem[0x5000..0x6000].fill(0);
        m.soc.flash.fails_next = Some(Failure::NothingDone);
        for expected in [0, 0xFF] {
            command(&mut m.soc, &[0x06]);
            command(&mut m.soc, &[0x20, 0, 0x50, 0]);
            assert!(m.soc.flash.mem[0x5000..0x6000].iter().all(|&b| b == expected));
        }
    }

    #[test]
    fn bounce_noise_loss_and_slowness_end_when_planned() {
        let mut m = resting();
        let kinds = [FaultKind::RadioLoss, FaultKind::KeyBounce, FaultKind::AnalogNoise, FaultKind::SlowFlash];
        let mut faults = Faults::from_seed(11, &kinds, 10..20);
        for p in &mut faults.planned {
            match &mut p.fault {
                Fault::RadioLoss { for_us, .. } | Fault::KeyBounce { for_us, .. } | Fault::AnalogNoise { for_us, .. } | Fault::SlowFlash { for_us, .. } => *for_us = 100,
                _ => unreachable!(),
            }
        }
        faults.apply(&mut m);
        m.run(240 * 50).unwrap();
        assert!(m.soc.radio.central.loss > 0.0 && m.soc.flash.times.is_some());
        assert!(m.soc.periph.smk.reality.bounce_us > 0 && m.soc.periph.smk.reality.noise > 0);
        m.run(240 * 100).unwrap();
        assert_eq!((m.soc.radio.central.loss, m.soc.flash.times, m.soc.periph.smk.reality), (0.0, None, Reality::default()));
    }
}
