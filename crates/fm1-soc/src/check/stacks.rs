use fm1_core::shadow::Frozen;
use fm1_core::Cpu;

const ANOTHER_STACK_BEYOND: u32 = 0x1000;
const ONE_STACK_SPANS: u32 = 0x10000;
const MOST_FRAMES: usize = 512;
const RETURNS_LOOKED_AT: usize = 4;
const CALLS_SHOWN: usize = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackUse {
    pub core: u8,
    pub interrupt_level: Option<u8>,
    pub from: u32,
    pub lowest: u32,
    pub at_us: u64,
    pub pc: u32,
    pub calls: Vec<u32>,
}

impl StackUse {
    pub fn depth(&self) -> u32 { self.from.saturating_sub(self.lowest) }
}

#[derive(Clone, Copy)]
struct Frame {
    site: u32,
    back: u32,
    sp: u32,
    activation: u64,
}

#[derive(Clone, Copy)]
struct Entry {
    frames: usize,
    sp: u32,
    level: u8,
}

#[derive(Default)]
struct Course {
    frames: Vec<Frame>,
    entries: Vec<Entry>,
    main: Option<usize>,
}

#[derive(Default)]
pub struct Stacks {
    pub uses: Vec<StackUse>,
    courses: [Course; 2],
    activations: u64,
}

impl Stacks {
    pub fn restart(&mut self) {
        self.courses = Default::default();
    }

    pub fn core_restarts(&mut self, core: usize) { self.courses[core] = Course::default(); }

    pub fn activation(&self, core: usize) -> u64 { self.courses[core].frames.last().map_or(0, |f| f.activation) }

    pub fn interrupted(&mut self, core: usize, cpu: &Cpu, back: u32, level: u8) {
        let course = &mut self.courses[core];
        course.entries.push(Entry { frames: course.frames.len(), sp: cpu.sp, level });
        self.push(core, back, back, cpu.sp);
    }

    fn push(&mut self, core: usize, site: u32, back: u32, sp: u32) {
        self.activations += 1;
        let Course { frames, entries, .. } = &mut self.courses[core];
        let floor = entries.last().map_or(0, |e| e.frames);
        while frames.len() > floor && frames.last().is_some_and(|f| f.sp < sp && sp - f.sp < ANOTHER_STACK_BEYOND) { frames.pop(); }
        if frames.len() >= MOST_FRAMES {
            if !entries.is_empty() { return; }
            frames.drain(..MOST_FRAMES / 2);
        }
        frames.push(Frame { site, back, sp, activation: self.activations });
    }

    pub fn top(&self, core: usize, sp: u32) -> u32 {
        let course = &self.courses[core];
        let main = course.main.map(|m| self.uses[m].from).filter(|&from| from >= sp && from - sp < ONE_STACK_SPANS);
        let entry = course.entries.last().map(|e| e.sp).filter(|&from| from >= sp && from - sp < ONE_STACK_SPANS);
        main.max(entry).unwrap_or(sp)
    }

    pub fn is_unused_part(&self, address: u32, current: [u32; 2]) -> bool {
        self.uses.iter().any(|u| (u.lowest..u.from).contains(&address)) && current.iter().any(|&sp| address < sp && sp - address < ONE_STACK_SPANS)
    }

    pub fn moved(&mut self, core: usize, cpu: &Cpu, before: &Frozen, bytes: u32, calls: bool, at_us: u64) -> Option<(u32, u32)> {
        let levels = cpu.irq_levels.len();
        while self.courses[core].entries.len() > levels {
            let entry = self.courses[core].entries.pop().unwrap();
            self.courses[core].frames.truncate(entry.frames);
        }
        if calls && cpu.pc != before.pc.wrapping_add(bytes) {
            self.push(core, before.pc, before.pc.wrapping_add(bytes), cpu.sp);
        } else if cpu.pc != before.pc.wrapping_add(bytes) {
            let course = &mut self.courses[core];
            let floor = course.entries.last().map_or(0, |e| e.frames + 1).max(course.frames.len().saturating_sub(RETURNS_LOOKED_AT));
            if let Some(at) = (floor..course.frames.len()).rev().find(|&i| course.frames[i].back == cpu.pc && cpu.sp >= course.frames[i].sp) { course.frames.truncate(at); }
        }
        if cpu.sp == 0 || cpu.sp == before.sp && (self.courses[core].main.is_some() || levels > 0) { return None; }
        let sp = cpu.sp;
        if before.depth == 0 && levels == 0 && cpu.user != before.user {
            self.switched(core, sp);
            return None;
        }
        let at = match self.courses[core].entries.last().copied() {
            Some(entry) => {
                if sp > entry.sp || entry.sp - sp >= ONE_STACK_SPANS { return None; }
                self.record(core, Some(entry.level), entry.sp)
            }
            None => self.main_stack(core, sp, before),
        };
        let used = &mut self.uses[at];
        let from = if used.interrupt_level.is_some() { self.courses[core].entries.last().unwrap().sp } else { used.from };
        if from - sp <= used.depth() && used.pc != 0 { return None; }
        (used.from, used.lowest, used.pc, used.at_us) = (from, sp, before.pc, at_us);
        used.calls.clear();
        used.calls.extend(self.courses[core].frames.iter().rev().take(CALLS_SHOWN).map(|f| f.site));
        Some((from, sp))
    }

    fn switched(&mut self, core: usize, sp: u32) {
        let same = |u: &StackUse| u.core as usize == core && u.interrupt_level.is_none() && u.from == sp;
        let at = self.uses.iter().position(same).unwrap_or_else(|| {
            self.uses.push(StackUse { core: core as u8, interrupt_level: None, from: sp, lowest: sp, at_us: 0, pc: 0, calls: vec![] });
            self.uses.len() - 1
        });
        let course = &mut self.courses[core];
        course.frames.clear();
        course.main = Some(at);
    }

    fn record(&mut self, core: usize, interrupt_level: Option<u8>, from: u32) -> usize {
        let same = |u: &StackUse| u.core as usize == core && u.interrupt_level == interrupt_level;
        self.uses.iter().position(same).unwrap_or_else(|| {
            self.uses.push(StackUse { core: core as u8, interrupt_level, from, lowest: from, at_us: 0, pc: 0, calls: vec![] });
            self.uses.len() - 1
        })
    }

    fn main_stack(&mut self, core: usize, sp: u32, before: &Frozen) -> usize {
        let at = match self.courses[core].main {
            Some(at) if sp.abs_diff(before.sp) < ANOTHER_STACK_BEYOND => at,
            _ => {
                let known = |u: &StackUse| u.core as usize == core && u.interrupt_level.is_none() && u.from >= sp && u.lowest.saturating_sub(ANOTHER_STACK_BEYOND) <= sp;
                self.uses.iter().position(known).unwrap_or_else(|| {
                    let from = if sp.abs_diff(before.sp) < ANOTHER_STACK_BEYOND { sp.max(before.sp) } else { sp };
                    self.uses.push(StackUse { core: core as u8, interrupt_level: None, from, lowest: from, at_us: 0, pc: 0, calls: vec![] });
                    self.uses.len() - 1
                })
            }
        };
        self.courses[core].main = Some(at);
        let used = &mut self.uses[at];
        if sp > used.from { used.from = sp; }
        at
    }
}
