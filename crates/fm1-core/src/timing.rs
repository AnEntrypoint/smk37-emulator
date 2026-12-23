use super::{op_cost8, Base, Fast, Op};

const EIGHTHS_OF_240_MHZ_PER_HALF_CYCLE_AT_360: (u64, u64) = (8, 3);
const NEVER_WAITED_FOR: u64 = 0;

#[derive(Clone, Debug, Default)]
pub struct Timing {
    now: u64,
    given_ticks: u64,
    value_ready: [u64; 16],
    address_ready: [u64; 16],
    open_pair_ends: Option<u64>,
    pair_began: u64,
    memory_free: u64,
}

struct Course { holds_core: u64, holds_memory: u64, value_after: u64, address_after: u64 }

const ADDRESS_LATER: u64 = 4;

fn halves_from_eighths(eighths: u32) -> u64 { (eighths as u64 * 3 + 4) / 8 }

fn long_product(raw: u32) -> Option<bool> {
    (raw & 0xef00 == 0xe100 && matches!(raw & 0xfe, 0xf8 | 0xfc | 0xfe)).then_some(raw & 0xfe != 0xf8)
}

fn is_load(f: &Fast) -> bool {
    matches!(f, Fast::Ld { .. } | Fast::LdW { .. } | Fast::LdWSp { .. } | Fast::LdBu { .. } | Fast::LdIdx { .. } | Fast::LdPost { .. } | Fast::LdPre { .. } | Fast::LdPostR { .. })
}

fn is_multiply(f: &Fast) -> bool {
    matches!(f, Fast::Alu3 { op: Op::Mul, .. } | Fast::Alu3I { op: Op::Mul, .. } | Fast::Alu2 { op: Op::Mul, .. } | Fast::Alu2I { op: Op::Mul, .. } | Fast::A4 { op: Op::Mul, .. })
}

fn half_cycles(f: &Fast, len: u8, taken: bool, back: bool) -> u64 {
    if let Fast::Raw { raw, .. } = f {
        if let Some(accumulates) = long_product(*raw) { return if accumulates { halves_from_eighths(25) } else { 4 }; }
    }
    if is_multiply(f) { return 4; }
    if is_load(f) { return 2; }
    match f {
        Fast::MovI { .. } if len >= 6 => 3,
        Fast::St { .. } | Fast::StW { .. } | Fast::StWSp { .. } | Fast::StIdx { .. } | Fast::StPost { .. } | Fast::StPre { .. } | Fast::StPostR { .. } => 2,
        Fast::LdPair { .. } | Fast::StPair { .. } => 6,
        Fast::Div { .. } => 20,
        Fast::FOp { op: 0..=2, .. } => 4,
        Fast::FOp { op: 3 | 7 | 8, .. } => 8,
        Fast::IfBlk { .. } => 4,
        Fast::Goto { .. } | Fast::GotoR { .. } | Fast::Tb { .. } | Fast::Call { .. } | Fast::CallR { .. } | Fast::Rts => 15,
        Fast::BrI { .. } | Fast::BrR { .. } | Fast::BrIEq { .. } | Fast::BrINe { .. } | Fast::BitBr { .. } | Fast::DecBr { .. } => match (taken, back) {
            (false, _) => 2,
            (true, true) => 14,
            (true, false) => 17,
        },
        Fast::PushRets { .. } | Fast::PopPc { .. } | Fast::PushMask { .. } | Fast::PopMask { .. } | Fast::PushRet | Fast::PopRet | Fast::PopRets
        | Fast::BlockMove { .. } | Fast::Rmw { .. } => halves_from_eighths(op_cost8(f, len, taken, back)),
        _ => 2,
    }
}

fn address_registers(f: &Fast) -> u16 {
    let of = |r: u8| 1u16 << (r & 15);
    match *f {
        Fast::Ld { b: Base::Reg(b), .. } | Fast::St { b: Base::Reg(b), .. } | Fast::LdPair { b: Base::Reg(b), .. } | Fast::StPair { b: Base::Reg(b), .. } => of(b),
        Fast::LdW { b, .. } | Fast::LdBu { b, .. } | Fast::StW { b, .. } | Fast::Rmw { b, .. } | Fast::MemA4 { b, .. } | Fast::LdPost { b, .. } | Fast::StPost { b, .. } => of(b),
        Fast::LdIdx { b, i, .. } | Fast::StIdx { b, i, .. } => of(b) | of(i),
        Fast::LdPre { b, .. } | Fast::StPre { b, .. } | Fast::LdPostR { b, .. } | Fast::StPostR { b, .. } => of(b),
        Fast::BlockMove { base, .. } => of(base),
        _ => 0,
    }
}

fn course(f: &Fast, len: u8, taken: bool, back: bool) -> Course {
    let holds_core = half_cycles(f, len, taken, back);
    let on_stack = matches!(f, Fast::PushRets { .. } | Fast::PopPc { .. } | Fast::PushMask { .. } | Fast::PopMask { .. } | Fast::PushRet | Fast::PopRet | Fast::PopRets | Fast::BlockMove { .. } | Fast::Rmw { .. } | Fast::MemA4 { .. });
    let holds_memory = match f {
        Fast::LdPair { .. } | Fast::StPair { .. } => 8,
        _ if on_stack => holds_core,
        _ if address_registers(f) != 0 || matches!(f, Fast::Ld { .. } | Fast::St { .. } | Fast::LdWSp { .. } | Fast::StWSp { .. }) => 4,
        _ => 0,
    };
    let late = is_multiply(f) || is_load(f) || matches!(f, Fast::LdPair { .. } | Fast::MinMax { .. } | Fast::Un { k: 2, .. });
    let value_after = holds_core + if late { 2 } else { 0 };
    Course { holds_core, holds_memory, value_after, address_after: value_after + ADDRESS_LATER }
}

fn registers(f: &Fast) -> (u16, u16) {
    let of = |r: u32| 1u16 << (r & 15);
    match f {
        Fast::Raw { raw, .. } if long_product(*raw).is_some() => {
            let pair = 0b11u16 << (*raw >> 29 << 1);
            let factors = of(*raw >> 20) | of(*raw >> 24);
            (if long_product(*raw) == Some(true) { factors | pair } else { factors }, pair)
        }
        _ => f.regs_rw().unwrap_or((0, 0)),
    }
}

impl Timing {
    pub(super) fn known(&mut self, f: &Fast, len: u8, taken: bool, back: bool, heads_a_pair: bool) -> u64 {
        let (reads, writes) = registers(f);
        let addresses = address_registers(f);
        let course = course(f, len, taken, back);
        let begins = if self.open_pair_ends.is_some() { self.pair_began } else { self.now };
        let waits = |mask: u16, ready: &[u64; 16]| (0..16).filter(|r| mask >> r & 1 != 0).map(|r| ready[r]).max().unwrap_or(NEVER_WAITED_FOR);
        let mut starts = begins.max(waits(reads & !addresses, &self.value_ready)).max(waits(addresses, &self.address_ready));
        if course.holds_memory != 0 {
            starts = starts.max(self.memory_free);
            self.memory_free = starts + course.holds_memory;
        }
        let ends = starts + course.holds_core;
        let steps_its_base = matches!(f, Fast::LdPost { .. } | Fast::StPost { .. } | Fast::LdPre { .. } | Fast::StPre { .. } | Fast::LdPostR { .. } | Fast::StPostR { .. } | Fast::BlockMove { .. });
        for r in (0..16).filter(|r| writes >> r & 1 != 0) {
            let stepped = steps_its_base && addresses >> r & 1 != 0;
            self.value_ready[r] = if stepped { ends } else { starts + course.value_after };
            self.address_ready[r] = if stepped { ends } else { starts + course.address_after };
        }
        self.finish(starts, ends, heads_a_pair)
    }

    pub(super) fn unknown(&mut self, eighths: u32, heads_a_pair: bool) -> u64 {
        let begins = if self.open_pair_ends.is_some() { self.pair_began } else { self.now };
        self.finish(begins, begins + halves_from_eighths(eighths).max(2), heads_a_pair)
    }

    fn finish(&mut self, starts: u64, ends: u64, heads_a_pair: bool) -> u64 {
        let ends = ends.max(self.open_pair_ends.take().unwrap_or(0));
        if heads_a_pair {
            self.pair_began = starts;
            self.open_pair_ends = Some(ends);
        }
        self.now = self.now.max(ends);
        let (up, down) = EIGHTHS_OF_240_MHZ_PER_HALF_CYCLE_AT_360;
        let more = (self.now * up / down).saturating_sub(self.given_ticks + 1);
        self.given_ticks += more + 1;
        more
    }

    pub fn half_cycles(&self) -> u64 { self.now }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOAD: Fast = Fast::LdW { d: 7, b: 3, off: 0 };
    const ADD: Fast = Fast::Alu3 { d: 4, a: 5, b: 6, op: Op::Add };
    const FLOAT_MULTIPLY: Fast = Fast::FOp { d: 4, a: 5, b: 6, op: 2 };
    const FLOAT_ACCUMULATE: Fast = Fast::FOp { d: 4, a: 5, b: 6, op: 7 };

    fn cycles(pattern: &[(Fast, bool)]) -> f64 {
        const COPIES: u32 = 64;
        let mut t = Timing::default();
        for _ in 0..COPIES { for (f, head) in pattern { t.known(f, 4, false, false, *head); } }
        t.half_cycles() as f64 / 2.0 / COPIES as f64
    }

    #[test]
    fn patterns_take_what_an_smk37_took_on_2026_12_10() {
        let float = |d, a, b, op| (Fast::FOp { d, a, b, op }, false);
        let load = |d, off| (Fast::LdW { d, b: 3, off }, false);
        let paired = |f| (f, true);
        assert_eq!(cycles(&[(ADD, false)]), 1.0);
        assert_eq!(cycles(&[(FLOAT_MULTIPLY, false)]), 2.0);
        assert_eq!(cycles(&[(FLOAT_ACCUMULATE, false)]), 4.0);
        assert_eq!(cycles(&[(FLOAT_ACCUMULATE, false), (Fast::AddRI { d: 7, s: 4, v: 1 }, false)]), 5.0);
        assert_eq!(cycles(&[(FLOAT_MULTIPLY, false), (Fast::AddRI { d: 7, s: 8, v: 1 }, false)]), 3.0);
        assert_eq!(cycles(&[load(5, 0), float(4, 5, 6, 7)]), 6.0);
        assert_eq!(cycles(&[load(5, 0), float(7, 5, 6, 2), float(4, 4, 7, 0)]), 6.0);
        assert!((cycles(&[(LOAD, false)]) - 2.0).abs() < 0.02);
        assert!((cycles(&[paired(FLOAT_ACCUMULATE), (LOAD, false)]) - 4.0).abs() < 0.02);
        assert!((cycles(&[(FLOAT_ACCUMULATE, false), (LOAD, false)]) - 5.0).abs() < 0.02);
        assert!((cycles(&[paired(FLOAT_MULTIPLY), (LOAD, false)]) - 2.0).abs() < 0.02);
        assert_eq!(cycles(&[load(5, 0), load(6, 4), float(4, 5, 6, 7)]), 8.0);
        assert_eq!(cycles(&[load(5, 0), load(6, 4), float(7, 5, 6, 2), float(4, 4, 7, 0)]), 8.0);
    }

    #[test]
    fn a_value_used_at_once_is_waited_for_as_on_an_fm1() {
        let used = (Fast::AddRI { d: 5, s: 7, v: 1 }, false);
        let pointed = (Fast::LdW { d: 9, b: 7, off: 0 }, false);
        let other = (Fast::MovI { d: 10, v: 0 }, false);
        let lost = |result: (Fast, bool), user: (Fast, bool)| cycles(&[result, user, other, other, other, other]) - cycles(&[result, other, other, other, user, other]);
        let multiply = (Fast::Alu3 { d: 7, a: 1, b: 2, op: Op::Mul }, false);
        assert_eq!(cycles(&[(LOAD, false), used]), 3.0);
        assert_eq!((lost((LOAD, false), used), lost((LOAD, false), pointed)), (1.0, 3.0));
        assert_eq!((lost(multiply, used), lost(multiply, pointed)), (1.0, 3.0));
        assert_eq!((lost((Fast::MovI { d: 7, v: 0 }, false), used), lost((Fast::MovI { d: 7, v: 0 }, false), pointed)), (0.0, 2.0));
        assert_eq!(cycles(&[(Fast::Alu3 { d: 7, a: 7, b: 2, op: Op::Mul }, false)]).round(), 3.0);
    }

    #[test]
    fn ticks_given_add_up_to_the_time_passed() {
        let mut t = Timing::default();
        let ticks: u64 = (0..300).map(|_| t.known(&FLOAT_MULTIPLY, 4, false, false, false) + 1).sum();
        assert_eq!(ticks, 300 * 4 * 8 / 3);
    }
}
