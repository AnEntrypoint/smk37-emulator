use fm1_soc::machine::{Machine, Options};
use fm1_soc::reality::Reality;
use fm1_soc::spiflash::FlashTimes;
use fm1_soc::{smk, Action};

const EDITOR: [u8; 4] = [0xF0, 0x7D, 0x46, 0x4C];
const COMMAND_BLUETOOTH: u8 = 52;
const COMMAND_MODULES: u8 = 84;
const SETTLED_AFTER_MS: u64 = 5000;
const CHIP: [u8; 3] = [0xB3, 0x60, 0x14];

pub struct Heard { pub at_us: u64, pub bytes: Vec<u8> }

#[derive(Clone, Copy, Default)]
pub struct Setup {
    pub strict: bool,
    pub reality: Reality,
    pub flash_times: Option<FlashTimes>,
    pub radio: bool,
}

pub struct Keyboard {
    pub m: Machine,
    pub usb_heard: Vec<Heard>,
    pub jack_heard: Vec<(u64, u8)>,
    pub radio_heard: Vec<Heard>,
}

impl Keyboard {
    pub fn on(package: &[u8], flash: Option<&[u8]>, setup: Setup) -> Result<Keyboard, String> {
        let options = Options { jit: !setup.strict, strict: setup.strict, lcd_timed: setup.strict, sfc: true, ..Default::default() };
        let mut m = Machine::from_package(package, None, &options)?;
        m.soc.flash.jedec = CHIP;
        if let Some(image) = flash { m.soc.restore_flash(image); }
        m.soc.make_real(setup.reality, setup.flash_times);
        m.soc.usb_plug();
        if setup.radio { m.soc.radio_on(); }
        Ok(Keyboard { m, usb_heard: vec![], jack_heard: vec![], radio_heard: vec![] })
    }

    pub fn microseconds(&self) -> u64 {
        let p = &self.m.soc.periph;
        (p.cycles as u128 * 1_000_000 / p.hz as u128) as u64
    }

    fn in_microseconds(&self, cycles: u64) -> u64 { (cycles as u128 * 1_000_000 / self.m.soc.periph.hz as u128) as u64 }

    pub fn run_until(&mut self, until_us: u64) -> Result<(), String> {
        while self.microseconds() < until_us {
            self.m.run(1000)?;
            let at_us = self.microseconds();
            self.m.soc.usb.events.clear();
            for bytes in self.m.soc.usb.midi_take() { self.usb_heard.push(Heard { at_us, bytes }); }
            let jack = std::mem::take(&mut self.m.soc.periph.jack_out);
            for (cycles, byte) in jack { let at = self.in_microseconds(cycles); self.jack_heard.push((at, byte)); }
            while let Some((cycles, bytes)) = self.m.soc.radio.central.from_keyboard.pop_front() {
                let at_us = self.in_microseconds(cycles);
                self.radio_heard.push(Heard { at_us, bytes });
            }
        }
        Ok(())
    }

    pub fn wait(&mut self, ms: u64) -> Result<(), String> { self.run_until(self.microseconds() + ms * 1000) }
    pub fn act(&mut self, action: Action) { self.m.soc.periph.apply(&action); }
    pub fn button(&mut self, which: u8, down: bool) { self.act(Action::Key { id: smk::BTN0 + which, down }); }
    pub fn flash(&self) -> Vec<u8> { self.m.soc.flash.mem.clone() }

    pub fn ask(&mut self, command: u8, arguments: &[u8], ms: u64) -> Result<Option<Vec<u8>>, String> {
        self.usb_heard.clear();
        let head = [&EDITOR[..], &[command]].concat();
        self.m.soc.usb.midi_send(&[&head[..], arguments, &[0xF7]].concat());
        for _ in 0..ms / 5 {
            self.wait(5)?;
            if let Some(reply) = self.usb_heard.iter().find(|h| h.bytes.starts_with(&head)) {
                return Ok(Some(reply.bytes[5..reply.bytes.len() - 1].to_vec()));
            }
        }
        Ok(None)
    }

    pub fn bluetooth_visible(&mut self) -> Result<Vec<u8>, String> {
        self.ask(COMMAND_BLUETOOTH, &[2, 1], 3000)?;
        self.ask(COMMAND_BLUETOOTH, &[1, 1], 10_000)?.ok_or_else(|| "the firmware does not answer the Bluetooth command".into())
    }

    pub fn statistics(&mut self) -> Result<Option<Vec<u8>>, String> { self.ask(72, &[32], 500) }

    pub fn install_modules(&mut self, bundle: &[u8]) -> Result<usize, String> {
        let files = module_files(bundle)?;
        for (slot, file) in files.iter().enumerate() {
            let slot = slot as u8;
            let step = |k: &mut Self, arguments: Vec<u8>, ms: u64| -> Result<(), String> {
                match k.ask(COMMAND_MODULES, &arguments, ms)? {
                    Some(answer) if answer.first() == Some(&0) || arguments[0] == 3 => Ok(()),
                    answer => Err(format!("module {slot}: {answer:?}")),
                }
            };
            step(self, [&[1, slot][..], &sevens(file.len(), 5)].concat(), 10_000)?;
            for (i, part) in file.chunks(256).enumerate() {
                step(self, [&[2, slot][..], &sevens(i * 256, 3), &packed(part)].concat(), 10_000)?;
            }
            step(self, vec![3, slot], 30_000)?;
        }
        Ok(files.len())
    }
}

pub fn flash_with_modules(package: &[u8], bundle: &[u8]) -> Result<Vec<u8>, String> {
    let mut k = Keyboard::on(package, None, Setup::default())?;
    k.wait(SETTLED_AFTER_MS)?;
    k.install_modules(bundle)?;
    k.wait(3000)?;
    Ok(k.flash())
}

fn sevens(n: usize, parts: usize) -> Vec<u8> { (0..parts).map(|i| (n >> (7 * i) & 127) as u8).collect() }

fn packed(from: &[u8]) -> Vec<u8> {
    from.chunks(7).flat_map(|group| {
        let tops = group.iter().enumerate().fold(0, |tops, (i, b)| tops | (b >> 7) << i);
        std::iter::once(tops).chain(group.iter().map(|b| b & 127))
    }).collect()
}

pub fn module_files(bundle: &[u8]) -> Result<Vec<&[u8]>, String> {
    let (mut at, mut files) = (0, vec![]);
    while at < bundle.len() {
        let head = bundle.get(at..at + 12).filter(|h| &h[..4] == b"MMD1").ok_or("not a module bundle")?;
        let length = u32::from_le_bytes(head[8..12].try_into().unwrap()) as usize;
        files.push(bundle.get(at..at + length).filter(|f| !f.is_empty()).ok_or("a module is cut short")?);
        at += length;
    }
    Ok(files)
}

const STRIKE_CURVE: [(f32, f32); 5] = [(5.0, 1.0), (640.0, 32.0), (800.0, 64.0), (920.0, 96.0), (980.0, 127.0)];

pub fn contact_gap_us(velocity: u8) -> u32 {
    let v = velocity.clamp(1, 127) as f32;
    let pair = STRIKE_CURVE.windows(2).find(|w| v <= w[1].1).unwrap_or(&STRIKE_CURVE[3..]);
    let x = pair[0].0 + (v - pair[0].1) * (pair[1].0 - pair[0].0) / (pair[1].1 - pair[0].1);
    ((1013.0 - x).max(1.0) * 100.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harder_strikes_close_the_contacts_sooner() {
        assert_eq!(contact_gap_us(127), 3300);
        assert!((1..127).all(|v| contact_gap_us(v) > contact_gap_us(v + 1)));
    }

    #[test]
    fn a_bundle_is_cut_into_its_modules() {
        let mut one = b"MMD1\0\0\0\0".to_vec();
        one.extend(16u32.to_le_bytes());
        one.extend([7; 4]);
        let two = [one.clone(), one].concat();
        assert_eq!(module_files(&two).unwrap().len(), 2);
        assert!(module_files(&two[..30]).is_err());
    }
}
