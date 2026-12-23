use crate::machine::Core1Bus;
use crate::Soc;
use fm1_core::Bus;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub address: u32,
    pub size: u32,
    pub write: bool,
    pub value: u32,
}

impl Access {
    pub fn end(&self) -> u32 { self.address.wrapping_add(self.size) }
}

#[derive(Default)]
pub struct Seen {
    pub accesses: Vec<Access>,
    pub lock: Option<(bool, bool)>,
    pub illegal: bool,
}

impl Seen {
    pub fn clear(&mut self) {
        self.accesses.clear();
        (self.lock, self.illegal) = (None, false);
    }
}

pub trait Reaches: Bus {
    fn soc(&mut self) -> &mut Soc;
}

impl Reaches for Soc {
    fn soc(&mut self) -> &mut Soc { self }
}

impl Reaches for Core1Bus<'_> {
    fn soc(&mut self) -> &mut Soc { self.soc }
}

pub struct Watched<'a, B: Bus> {
    pub inner: &'a mut B,
    pub seen: &'a mut Seen,
}

impl<B: Bus> Watched<'_, B> {
    fn note(&mut self, address: u32, size: u32, write: bool, value: u32) {
        self.seen.accesses.push(Access { address, size, write, value });
    }
}

impl<B: Bus> Bus for Watched<'_, B> {
    fn read8(&mut self, a: u32) -> u8 {
        let v = self.inner.read8(a);
        self.note(a, 1, false, v as u32);
        v
    }
    fn read16(&mut self, a: u32) -> u16 {
        let v = self.inner.read16(a);
        self.note(a, 2, false, v as u32);
        v
    }
    fn read32(&mut self, a: u32) -> u32 {
        let v = self.inner.read32(a);
        self.note(a, 4, false, v);
        v
    }
    fn fetch32(&mut self, a: u32) -> u32 { self.inner.fetch32(a) }
    fn look32(&mut self, a: u32) -> u32 { self.inner.look32(a) }
    fn write8(&mut self, a: u32, v: u8) {
        self.note(a, 1, true, v as u32);
        self.inner.write8(a, v)
    }
    fn write16(&mut self, a: u32, v: u16) {
        self.note(a, 2, true, v as u32);
        self.inner.write16(a, v)
    }
    fn write32(&mut self, a: u32, v: u32) {
        self.note(a, 4, true, v);
        self.inner.write32(a, v)
    }
    fn tick(&mut self) -> bool { self.inner.tick() }
    fn irq_pending(&self) -> bool { self.inner.irq_pending() }
    fn tick_room(&self) -> u64 { self.inner.tick_room() }
    fn add_ticks(&mut self, n: u64) { self.inner.add_ticks(n) }
    fn hw_lock(&mut self, core: u32, set: bool) -> bool {
        let granted = self.inner.hw_lock(core, set);
        self.seen.lock = Some((set, granted));
        granted
    }
    fn spin(&mut self, core: u32, address: u32) { self.inner.spin(core, address) }
    fn next_tick_due(&self) -> bool { self.inner.next_tick_due() }
    fn idle(&mut self, core: u32) { self.inner.idle(core) }
    fn illegal(&mut self, core: u32) -> bool {
        self.seen.illegal = true;
        self.inner.illegal(core)
    }
    fn irq_window(&mut self) { self.inner.irq_window() }
    fn service(&mut self) { self.inner.service() }
    fn code_writes(&self) -> Option<u64> { self.inner.code_writes() }
    fn code_mark(&mut self, lo: u32, hi: u32) { self.inner.code_mark(lo, hi) }
    fn fetch_cost(&mut self, pc: u32) { self.inner.fetch_cost(pc) }
}

pub struct Replay<'a, B: Bus> {
    pub code: &'a mut B,
    pub loads: &'a [(Access, u32)],
    pub fill: u32,
    pub next: usize,
    pub strayed: bool,
    pub granted: bool,
    pub stores: Vec<Access>,
}

impl<B: Bus> Replay<'_, B> {
    fn load(&mut self, address: u32, size: u32) -> u32 {
        let load = self.loads.get(self.next).copied();
        self.next += 1;
        match load {
            Some((was, undefined)) if was.size == size => {
                self.strayed |= was.address != address;
                was.value & !undefined | self.fill & undefined
            }
            _ => {
                self.strayed = true;
                0
            }
        }
    }
    fn store(&mut self, address: u32, size: u32, value: u32) {
        self.stores.push(Access { address, size, write: true, value });
    }
}

impl<B: Bus> Bus for Replay<'_, B> {
    fn read8(&mut self, a: u32) -> u8 { self.load(a, 1) as u8 }
    fn read16(&mut self, a: u32) -> u16 { self.load(a, 2) as u16 }
    fn read32(&mut self, a: u32) -> u32 { self.load(a, 4) }
    fn fetch32(&mut self, a: u32) -> u32 { self.code.fetch32(a) }
    fn look32(&mut self, a: u32) -> u32 { self.code.look32(a) }
    fn write8(&mut self, a: u32, v: u8) { self.store(a, 1, v as u32) }
    fn write16(&mut self, a: u32, v: u16) { self.store(a, 2, v as u32) }
    fn write32(&mut self, a: u32, v: u32) { self.store(a, 4, v) }
    fn hw_lock(&mut self, _core: u32, _set: bool) -> bool { self.granted }
    fn illegal(&mut self, _core: u32) -> bool { true }
}
