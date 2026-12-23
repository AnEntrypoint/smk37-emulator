use super::{timing, Bus, CoreError, Cpu, Fast};

pub const WORDS: usize = 28;
pub const REGISTERS: usize = 16;
const RETURN: usize = 16;
const SPECIAL: usize = 17;
pub const FLAGS: usize = 24;
const REPEATS: usize = 25;
const USER_STACK: usize = 26;
const SYSTEM_STACK: usize = 27;
const LONGEST_PAIR_CHAIN: u32 = 4;

#[derive(Clone)]
pub struct Frozen {
    pub pc: u32,
    pub words: [u32; WORDS],
    pub sp: u32,
    pub user: bool,
    pub depth: usize,
    user_irq: u32,
    insn_count: u64,
    rep_start: u32,
    rep_end: u32,
    rep_reg: Option<usize>,
    pred_skips: Vec<(u32, u32, u32)>,
    pair_pending: Option<([u32; 16], [u32; 16])>,
    stuck_on: Option<&'static str>,
    unknown_const_count: u64,
    ie: bool,
    irq_levels: Vec<u8>,
    nest_ok: bool,
    hold_irq: u32,
    pc_out: bool,
    pc_trip: bool,
    timing: timing::Timing,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Here {
    pub bytes: u32,
    pub reads: u16,
    pub writes: u16,
    pub registers_known: bool,
    pub uses_flags: bool,
    pub calls: bool,
    pub takes_byte_lock: bool,
    pub indexed_store_from: Option<u8>,
}

impl Cpu {
    pub fn words(&self) -> [u32; WORDS] {
        let mut w = [0; WORDS];
        w[..REGISTERS].copy_from_slice(&self.regs);
        w[RETURN] = self.rets;
        w[SPECIAL..FLAGS].copy_from_slice(&self.sreg_store);
        w[FLAGS] = self.flags;
        w[REPEATS] = self.rep_count;
        w[USER_STACK] = self.usp;
        w[SYSTEM_STACK] = self.ssp;
        w
    }

    pub fn set_words(&mut self, w: &[u32; WORDS]) {
        self.regs.copy_from_slice(&w[..REGISTERS]);
        self.rets = w[RETURN];
        self.sreg_store.copy_from_slice(&w[SPECIAL..FLAGS]);
        self.flags = w[FLAGS];
        self.rep_count = w[REPEATS];
        self.usp = w[USER_STACK];
        self.ssp = w[SYSTEM_STACK];
    }

    pub fn freeze(&self) -> Frozen {
        Frozen {
            pc: self.pc,
            words: self.words(),
            sp: self.sp,
            user: self.user,
            depth: self.irq_levels.len(),
            user_irq: self.user_irq,
            insn_count: self.insn_count,
            rep_start: self.rep_start,
            rep_end: self.rep_end,
            rep_reg: self.rep_reg,
            pred_skips: self.pred_skips.clone(),
            pair_pending: self.pair_pending,
            stuck_on: self.stuck_on,
            unknown_const_count: self.unknown_const_count,
            ie: self.ie,
            irq_levels: self.irq_levels.clone(),
            nest_ok: self.nest_ok,
            hold_irq: self.hold_irq,
            pc_out: self.pc_out,
            pc_trip: self.pc_trip,
            timing: self.timing.clone(),
        }
    }

    pub fn thaw(&mut self, f: &Frozen) {
        self.pc = f.pc;
        self.set_words(&f.words);
        self.sp = f.sp;
        self.user = f.user;
        self.user_irq = f.user_irq;
        self.insn_count = f.insn_count;
        (self.rep_start, self.rep_end, self.rep_reg) = (f.rep_start, f.rep_end, f.rep_reg);
        self.pred_skips.clone_from(&f.pred_skips);
        self.pair_pending = f.pair_pending;
        self.stuck_on = f.stuck_on;
        self.unknown_const_count = f.unknown_const_count;
        self.ie = f.ie;
        self.irq_levels.clone_from(&f.irq_levels);
        (self.nest_ok, self.hold_irq) = (f.nest_ok, f.hold_irq);
        (self.pc_out, self.pc_trip) = (f.pc_out, f.pc_trip);
        self.timing.clone_from(&f.timing);
    }

    pub fn interrupts_open(&self) -> bool {
        self.ie && self.sreg_store[0] & 0x100 != 0 && (self.irq_levels.is_empty() || self.nest_ok)
    }

    pub fn globally_enabled(&self) -> (bool, bool) { (self.ie, self.sreg_store[0] & 0x100 != 0) }

    pub fn between_constructs(&self) -> bool {
        self.rep_end == 0 && self.pred_skips.is_empty() && self.pair_pending.is_none() && self.hold_irq == 0
    }

    pub fn step_whole<B: Bus>(&mut self, bus: &mut B) -> Result<u32, CoreError> {
        let mut steps = 0;
        loop {
            if steps > 0 { bus.tick(); }
            self.step(bus)?;
            steps += 1;
            if self.pair_pending.is_none() || steps == LONGEST_PAIR_CHAIN { return Ok(steps); }
        }
    }

    pub fn here<B: Bus>(&mut self, bus: &mut B) -> Result<Here, CoreError> {
        let mut all = Here { registers_known: true, ..Here::default() };
        for _ in 0..LONGEST_PAIR_CHAIN {
            let slot = self.fetch_at(bus, self.pc + all.bytes)?;
            let line = self.icache[slot];
            all.bytes += line.len as u32;
            match line.fast.and_then(|f| f.regs_rw()) {
                Some((reads, writes)) => (all.reads, all.writes) = (all.reads | reads, all.writes | writes),
                None => all.registers_known = false,
            }
            all.uses_flags |= line.fast.is_none_or(|f| f.reads_flags() || f.sets_flags());
            if let Some(Fast::StIdx { b, .. }) = line.fast { all.indexed_store_from = Some(b); }
            if let Some(x) = self.icache_x[slot] {
                all.calls |= x.pre.syntax.starts_with("call");
                all.takes_byte_lock |= x.pre.syntax.starts_with("testset");
            }
            if !line.pair_head { break; }
        }
        Ok(all)
    }

    pub fn constants_here<B: Bus>(&mut self, bus: &mut B, into: &mut Vec<u32>) {
        let mut pc = self.pc;
        for _ in 0..LONGEST_PAIR_CHAIN {
            let Ok(slot) = self.fetch_at(bus, pc) else { return };
            let line = self.icache[slot];
            if let Some(x) = self.icache_x[slot] { into.extend(x.entry.slots.iter().map(|s| s.value(x.win) as u32)); }
            match line.fast {
                Some(Fast::BrI { v, .. } | Fast::BrIEq { v, .. } | Fast::BrINe { v, .. } | Fast::DecBr { v, .. }) => into.push(v),
                Some(Fast::IfBlk { rv, .. }) => into.push(rv),
                Some(Fast::BitBr { mv, .. }) => into.push(mv),
                _ => {}
            }
            if !line.pair_head { return; }
            pc += line.len as u32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat(Vec<u8>);
    impl Bus for Flat {
        fn read8(&mut self, a: u32) -> u8 { self.0.get(a as usize).copied().unwrap_or(0) }
        fn read16(&mut self, a: u32) -> u16 { u16::from_le_bytes([self.read8(a), self.read8(a + 1)]) }
        fn read32(&mut self, a: u32) -> u32 { u32::from_le_bytes([self.read8(a), self.read8(a + 1), self.read8(a + 2), self.read8(a + 3)]) }
        fn write8(&mut self, a: u32, v: u8) { if let Some(b) = self.0.get_mut(a as usize) { *b = v; } }
        fn write16(&mut self, a: u32, v: u16) { for (i, b) in v.to_le_bytes().into_iter().enumerate() { self.write8(a + i as u32, b); } }
        fn write32(&mut self, a: u32, v: u32) { for (i, b) in v.to_le_bytes().into_iter().enumerate() { self.write8(a + i as u32, b); } }
    }

    #[test]
    fn a_thawed_core_runs_the_same_instruction_again() {
        let mut bus = Flat([&[0xc5, 0x21][..], &[0; 30]].concat());
        let mut cpu = Cpu::new(0);
        cpu.regs[5] = 41;
        let before = cpu.freeze();
        assert_eq!(cpu.step_whole(&mut bus).unwrap(), 1);
        assert_eq!((cpu.regs[5], cpu.pc), (42, 2));
        cpu.thaw(&before);
        assert_eq!((cpu.regs[5], cpu.pc, cpu.insn_count), (41, 0, 0));
        cpu.step_whole(&mut bus).unwrap();
        assert_eq!((cpu.regs[5], cpu.pc), (42, 2));
    }

    #[test]
    fn a_pair_is_one_step_and_its_registers_are_known() {
        let mut bus = Flat([&[0x55, 0xd6, 0x35, 0x62][..], &[0; 28]].concat());
        let mut cpu = Cpu::new(0);
        let here = cpu.here(&mut bus).unwrap();
        assert_eq!(here.bytes, 4);
        assert_ne!(here.reads & 1 << 3, 0);
        assert_eq!(cpu.step_whole(&mut bus).unwrap(), 2);
        assert_eq!(cpu.pc, 4);
    }
}
