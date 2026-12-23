use crate::{Soc, OVL_BASE, RAM_BASE, SRAM2_BASE};

#[derive(Clone, Copy)]
pub struct Space {
    ram: u32,
    overlay: u32,
    second: u32,
}

impl Space {
    pub fn of(soc: &Soc) -> Space {
        Space { ram: soc.ram.len() as u32, overlay: soc.ovl.len() as u32, second: soc.sram2.len() as u32 }
    }

    pub fn len(&self) -> usize { (self.ram + self.overlay + self.second) as usize }

    #[inline]
    pub fn spot(&self, address: u32) -> Option<usize> {
        let ram = address.wrapping_sub(RAM_BASE);
        if ram < self.ram { return Some(ram as usize); }
        let overlay = address.wrapping_sub(OVL_BASE);
        if overlay < self.overlay { return Some((self.ram + overlay) as usize); }
        let second = address.wrapping_sub(SRAM2_BASE);
        (second < self.second).then(|| (self.ram + self.overlay + second) as usize)
    }

    pub fn address(&self, spot: usize) -> u32 {
        let spot = spot as u32;
        if spot < self.ram { return RAM_BASE + spot; }
        if spot < self.ram + self.overlay { return OVL_BASE + spot - self.ram; }
        SRAM2_BASE + spot - self.ram - self.overlay
    }

    #[inline]
    pub fn span(&self, address: u32, size: u32) -> std::ops::Range<usize> {
        match self.spot(address) {
            Some(from) => from..(from + size as usize).min(self.len()),
            None => 0..0,
        }
    }
}
