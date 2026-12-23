use crate::{OVL_BASE, RAM_BASE, SRAM2_BASE, XIP_BASE};
use std::ops::Range;

const HALFWORD: u32 = 2;

struct Window {
    base: u32,
    executed: Vec<bool>,
}

pub struct Coverage {
    windows: [Window; 4],
}

impl Coverage {
    pub fn new() -> Coverage {
        let window = |base, bytes: usize| Window { base, executed: vec![false; bytes / HALFWORD as usize] };
        Coverage { windows: [window(XIP_BASE, 1 << 20), window(RAM_BASE, 1 << 21), window(OVL_BASE, 1 << 19), window(SRAM2_BASE, 1 << 18)] }
    }

    fn place(&self, address: u32) -> Option<(usize, usize)> {
        self.windows.iter().enumerate().find_map(|(w, window)| {
            let at = (address.wrapping_sub(window.base) / HALFWORD) as usize;
            (address >= window.base && at < window.executed.len()).then_some((w, at))
        })
    }

    pub fn executed(&mut self, pc: u32, bytes: u32) {
        let Some((w, at)) = self.place(pc) else { return };
        let all = &mut self.windows[w].executed;
        let end = (at + (bytes / HALFWORD) as usize).min(all.len());
        all[at..end].fill(true);
    }

    pub fn was_executed(&self, address: u32) -> bool { self.place(address).is_some_and(|(w, at)| self.windows[w].executed[at]) }

    pub fn ranges(&self) -> Vec<Range<u32>> {
        let mut found: Vec<Range<u32>> = vec![];
        for window in &self.windows {
            for (i, _) in window.executed.iter().enumerate().filter(|(_, &e)| e) {
                let from = window.base + i as u32 * HALFWORD;
                match found.last_mut() {
                    Some(last) if last.end == from => last.end = from + HALFWORD,
                    _ => found.push(from..from + HALFWORD),
                }
            }
        }
        found.sort_by_key(|r| r.start);
        found
    }
}
