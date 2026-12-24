use crate::{Soc, RAM_BASE};

const HIGHS: u32 = 0x1eee280;
const LOWS: u32 = 0x1eee2c0;
const ENABLES: [u32; 2] = [0x1eee348, 0x1eee34c];
const BROKEN_WINDOWS: [u32; 2] = [0x1eee360, 0x1eee364];
const CAUSES: [u32; 2] = [13, 11];
const WINDOWS: u32 = 8;
const BREACHES_KEPT: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breach { pub core: usize, pub window: u32, pub addr: u32, pub at_cycle: u64 }

#[derive(Default)]
pub struct WriteLimits {
    pub(crate) armed: bool,
    windows: [Vec<(u32, u32, u32)>; 2],
    pub lands: bool,
    pub interrupts_core_0: bool,
    pub breaches: Vec<Breach>,
}

pub(crate) fn sets_them(addr: u32) -> bool {
    (HIGHS..HIGHS + 4 * WINDOWS).contains(&addr) || (LOWS..LOWS + 4 * WINDOWS).contains(&addr) || ENABLES.contains(&addr)
}

impl Soc {
    pub(crate) fn renew_write_limits(&mut self) {
        for core in 0..2 {
            let enabled = self.sfr_get(ENABLES[core]);
            self.limits.windows[core] = (0..WINDOWS).filter(|n| enabled >> n & 1 != 0).map(|n| (n, self.sfr_get(LOWS + 4 * n), self.sfr_get(HIGHS + 4 * n))).filter(|(_, low, high)| low <= high).collect();
        }
        self.limits.armed = self.limits.windows.iter().any(|w| !w.is_empty());
        let end = RAM_BASE + self.ram.len() as u32;
        for (_, low, high) in self.limits.windows.concat() {
            if low < end && high >= RAM_BASE { self.ram.limit(low.max(RAM_BASE) - RAM_BASE, high.min(end - 1) - RAM_BASE); }
        }
    }

    #[cold]
    #[inline(never)]
    pub(crate) fn is_kept_out(&mut self, addr: u32, bytes: u32) -> bool {
        let core = self.core1_charging as usize;
        let last = addr.wrapping_add(bytes - 1);
        let hit = self.limits.windows[core].iter().filter(|(_, low, high)| addr <= *high && last >= *low).fold(0, |hit, (n, ..)| hit | 1u32 << n);
        if hit == 0 { return false; }
        if self.limits.breaches.len() < BREACHES_KEPT { self.limits.breaches.push(Breach { core, window: hit.trailing_zeros(), addr, at_cycle: self.periph.cycles }); }
        let broken_before = self.sfr_get(BROKEN_WINDOWS[core]);
        self.sfr_set(BROKEN_WINDOWS[core], broken_before | hit);
        self.dbg_cause |= 1 << CAUSES[core];
        self.raise_exception_on(if self.limits.interrupts_core_0 { 0 } else { core as u32 });
        !self.limits.lands
    }

    pub(crate) fn not_by_a_core<T>(&mut self, does: impl FnOnce(&mut Soc) -> T) -> T {
        let armed = std::mem::take(&mut self.limits.armed);
        let done = does(self);
        self.limits.armed = armed;
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm1_core::Bus;

    const LOW: u32 = RAM_BASE + 0x1000;
    const HIGH: u32 = RAM_BASE + 0x1fff;

    fn armed(window: u32, enabled_on: usize) -> Soc {
        let mut soc = Soc::new(1 << 20, vec![0; 256]);
        for bank in [0x1eef100, 0x1eef300] { soc.write32(bank, 0xf << 4); }
        soc.write32(HIGHS + 4 * window, HIGH);
        soc.write32(LOWS + 4 * window, LOW);
        soc.write32(ENABLES[enabled_on], 1 << window);
        soc
    }

    fn as_core<T>(soc: &mut Soc, core: usize, does: impl FnOnce(&mut Soc) -> T) -> T {
        soc.core1_charging = core == 1;
        let done = does(soc);
        soc.core1_charging = false;
        done
    }

    #[test]
    fn a_core_is_kept_out_of_its_own_windows_only() {
        for core in 0..2 {
            let mut soc = armed(3, core);
            as_core(&mut soc, 1 - core, |s| s.write32(LOW, 0x1111_1111));
            assert_eq!((soc.read32(LOW), soc.dbg_cause, soc.periph.any_pending()), (0x1111_1111, 0, false));
            as_core(&mut soc, core, |s| s.write32(LOW, 0x2222_2222));
            assert_eq!(soc.read32(LOW), 0x1111_1111);
            assert_eq!(soc.dbg_cause, 1 << [13, 11][core]);
            assert_eq!((soc.read32(0x1eee360), soc.read32(0x1eee364)), if core == 0 { (8, 0) } else { (0, 8) });
            assert_eq!(soc.periph.pending_irq_for(core as u32), Some((1, 7)));
            assert_eq!(soc.periph.pending_irq_for(1 - core as u32), None);
            assert_eq!(soc.limits.breaches.iter().map(|b| (b.core, b.window, b.addr)).collect::<Vec<_>>(), [(core, 3, LOW)]);
        }
    }

    #[test]
    fn a_window_holds_both_its_ends() {
        for (at, bytes, kept_out) in [(LOW - 4, 4, false), (LOW - 1, 1, false), (LOW, 1, true), (LOW, 4, true), (HIGH, 1, true), (HIGH - 1, 2, true), (HIGH - 3, 4, true), (HIGH + 1, 1, false), (HIGH + 1, 4, false)] {
            let mut soc = armed(0, 0);
            match bytes { 1 => soc.write8(at, 0x5a), 2 => soc.write16(at, 0x5a5a), _ => soc.write32(at, 0x5a5a_5a5a) }
            assert_eq!(soc.read8(at) == 0, kept_out, "{at:#x} {bytes}");
            assert_eq!(soc.dbg_cause != 0, kept_out, "{at:#x} {bytes}");
        }
    }

    #[test]
    fn nothing_is_kept_out_before_it_is_enabled_or_after() {
        let mut soc = armed(1, 0);
        soc.write32(ENABLES[0], 0);
        soc.write32(LOW, 7);
        assert_eq!((soc.read32(LOW), soc.dbg_cause), (7, 0));
        soc.write32(ENABLES[0], 4);
        soc.write32(LOW, 9);
        assert_eq!((soc.read32(LOW), soc.dbg_cause), (9, 0));
    }

    #[test]
    fn a_unit_writes_where_a_core_may_not() {
        let mut soc = armed(0, 0);
        soc.not_by_a_core(|s| s.write32(LOW, 5));
        assert_eq!((soc.read32(LOW), soc.dbg_cause), (5, 0));
        soc.write32(LOW, 6);
        assert_eq!(soc.read32(LOW), 5);
    }

    #[test]
    fn what_is_not_known_of_the_chip_can_be_set_either_way() {
        let mut soc = armed(0, 1);
        (soc.limits.lands, soc.limits.interrupts_core_0) = (true, true);
        as_core(&mut soc, 1, |s| s.write32(LOW, 5));
        assert_eq!((soc.read32(LOW), soc.dbg_cause), (5, 1 << 11));
        assert_eq!((soc.periph.pending_irq_for(0), soc.periph.pending_irq_for(1)), (Some((1, 7)), None));
    }

    #[test]
    fn compiled_stores_ask_the_bus_for_every_word_of_a_window() {
        let soc = armed(0, 0);
        let asks = |at: u32| soc.ram.is_code(at - RAM_BASE);
        assert!((LOW..=HIGH).all(asks) && !asks(LOW - 8) && !asks(HIGH + 1));
    }
}
