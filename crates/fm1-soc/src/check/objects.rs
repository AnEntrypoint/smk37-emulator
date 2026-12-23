#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub address: u32,
    pub size: u32,
    pub is_code: bool,
}

const NEIGHBOURS_LOOKED_AT: usize = 8;
const NEAREST_WITHIN: u32 = 0x10000;

#[derive(Default)]
pub struct Objects {
    sorted: Vec<Symbol>,
}

impl Objects {
    pub fn new(mut symbols: Vec<Symbol>) -> Objects {
        symbols.sort_by(|a, b| (a.address, std::cmp::Reverse(a.size), &a.name).cmp(&(b.address, std::cmp::Reverse(b.size), &b.name)));
        Objects { sorted: symbols }
    }

    pub fn is_empty(&self) -> bool { self.sorted.is_empty() }

    pub fn get(&self, at: usize) -> &Symbol { &self.sorted[at] }

    fn starting_up_to(&self, address: u32) -> usize { self.sorted.partition_point(|s| s.address <= address) }

    pub fn holding(&self, address: u32) -> Option<usize> {
        let end = self.starting_up_to(address);
        (end.saturating_sub(NEIGHBOURS_LOOKED_AT)..end).rev().find(|&i| address - self.sorted[i].address < self.sorted[i].size)
    }

    pub fn name(&self, address: u32) -> String {
        let nearest = || self.starting_up_to(address).checked_sub(1).filter(|&i| self.sorted[i].size == 0 && address - self.sorted[i].address < NEAREST_WITHIN);
        match self.holding(address).or_else(nearest).map(|i| &self.sorted[i]) {
            Some(s) if s.address == address => format!("{address:#010x} ({})", s.name),
            Some(s) => format!("{address:#010x} ({}+{:#x})", s.name, address - s.address),
            None => format!("{address:#010x}"),
        }
    }
}
