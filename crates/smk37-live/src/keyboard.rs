use crate::{boot, right_of_way};
use crate::examine::Examination;
use fm1_core::Bus;
use fm1_soc::machine::{Machine, Options};
use fm1_soc::reality::Reality;
use fm1_soc::spiflash::FlashTimes;
use fm1_soc::{smk, Action, Board};
use std::collections::BTreeSet;

const EDITOR: [u8; 4] = [0xF0, 0x7D, 0x46, 0x4C];
const COMMAND_BLUETOOTH: u8 = 52;
const COMMAND_STATISTICS: u8 = 72;
const COMMAND_MODULES: u8 = 84;
const SETTLED_AFTER_MS: u64 = 5000;
const CHIP: [u8; 3] = [0xB3, 0x60, 0x14];
pub const CHIP_EVERY_FIRMWARE_KNOWS: [u8; 3] = [0x85, 0x60, 0x14];
const LOADER_HOME: u32 = 0x01C0_A800;
const APPLICATION_ENTRY: u32 = 0x0200_0120;
const APPLICATION_IN_FLASH: u32 = 0x4000;
const KEPT_OVER_THE_HANDOVER: std::ops::Range<u32> = 0x01C7_FC00..0x01C7_FE80;
const RESULT_OF_THE_START: u32 = 0x01C7_FD82;
const PRIVATE_PART_OF_THE_REQUEST: u32 = 0x01C7_FDB0;
const UPDATER_CONTEXT: u32 = 0x01C0_A700;
const UPDATER_CLOCKS: u32 = UPDATER_CONTEXT + 24;
const CRYSTAL_HZ: u32 = 24_000_000;
const PROCESSOR_HZ: u32 = 360_000_000;
const RESET_BUTTON: u32 = 17 | 8 << 16;
pub const BEGUN_BY_US: u64 = 2_000_000;
const EMPTY_PACKETS_NOTED: u64 = 20;
const SECTOR: usize = 4096;
const INSTRUCTIONS_A_LOOK: u32 = 1000;
const KEY_TRAVEL_US: u32 = 8000;
pub const FRAMES_A_MICROSECOND: f64 = 24.0 / 544.0;
pub const WAV_RATE: u32 = 44118;

pub const KNOB_BANK: u8 = 0;
pub const FADER_BANK: u8 = 1;
pub const BACK: u8 = 2;
pub const OUT: u8 = 3;
pub const OCTAVE_DOWN: u8 = 4;
pub const OCTAVE_UP: u8 = 5;
pub const ARP: u8 = 6;
pub const NOTE_REPEAT: u8 = 7;
pub const SCALE: u8 = 8;
pub const CHORD: u8 = 9;
pub const GLOBE: u8 = 10;
pub const BT: u8 = 11;
pub const PATCH: u8 = 12;
pub const PARA: u8 = 13;
pub const FX: u8 = 14;
pub const SEQ: u8 = 15;
pub const PLAY: u8 = 16;
pub const REC: u8 = 17;

pub struct LongestTurn { pub ms: f64, pub ended_at_us: u64 }

pub struct Heard { pub at_us: u64, pub bytes: Vec<u8> }

#[derive(Clone, Debug)]
pub struct Write { pub at_us: u64, pub sector: Option<usize>, pub operations: u32 }

#[derive(Clone, Copy, Default)]
pub struct Setup {
    pub strict: bool,
    pub reality: Reality,
    pub flash_times: Option<FlashTimes>,
    pub radio: bool,
    pub battery: bool,
    pub examine: Option<&'static Examination>,
    pub chip: Option<[u8; 3]>,
    pub bootloader: Option<&'static [u8]>,
    pub turn: Option<u32>,
}

pub struct Handover { pub image: Vec<u8>, pub kept: Vec<u8>, pub stream_end: u32 }

impl Setup {
    pub fn strict(strict: bool) -> Setup { Setup { strict, ..Default::default() } }
    fn options(&self) -> Options { Options { jit: !self.strict, strict: self.strict, lcd_timed: self.strict, sfc: true, ..Default::default() } }
}

pub struct Keyboard {
    pub m: Machine,
    pub heard: Vec<Heard>,
    pub jack_heard: Vec<(u64, u8)>,
    pub radio_heard: Vec<Heard>,
    pub writes: Vec<Write>,
    pub touched: BTreeSet<usize>,
    pub usb_empty_at: Vec<u64>,
    sound_from: usize,
    guarded: Vec<(usize, Vec<u8>)>,
    flash_seen: u32,
    flash_operations: u32,
    flash_was: Vec<u8>,
    examine: Option<&'static Examination>,
    examined_package: bool,
    checks_from_us: Option<u64>,
    starts_through_the_bootloader: Option<u32>,
    pub download_mode_from_us: Option<u64>,
}

impl Drop for Keyboard {
    fn drop(&mut self) { if let Some(e) = self.examine { e.end(&mut self.m, self.examined_package && self.starts_through_the_bootloader.is_none()); } }
}

impl Keyboard {
    fn around(m: Machine) -> Keyboard {
        let (flash_operations, flash_was, flash_seen) = (m.soc.flash.ops, m.soc.flash.mem.clone(), m.soc.flash.revision);
        Keyboard { m, heard: vec![], jack_heard: vec![], radio_heard: vec![], writes: vec![], touched: BTreeSet::new(), usb_empty_at: vec![], sound_from: 0, guarded: vec![], flash_seen, flash_operations, flash_was, examine: None, examined_package: false, checks_from_us: None, starts_through_the_bootloader: None, download_mode_from_us: None }
    }

    pub fn on(package: &[u8], flash: Option<&[u8]>, setup: Setup) -> Result<Keyboard, String> {
        let mut m = Machine::from_package(package, None, &setup.options())?;
        m.soc.flash.jedec = setup.chip.unwrap_or(CHIP);
        if let Some(image) = flash { m.soc.restore_flash(image); }
        if let Some(container) = setup.bootloader { boot::install(&mut m, container)?; }
        m.soc.make_real(setup.reality, setup.flash_times);
        if !setup.battery { m.soc.usb_plug(); }
        if setup.radio { m.soc.radio_on(); }
        if let Some(turn) = setup.turn { m.soc.slice = turn.max(1); }
        if let Some(e) = setup.examine { e.injure(&mut m); }
        let mut k = Keyboard::around(m);
        k.examine = setup.examine;
        k.examined_package = setup.examine.is_some_and(|e| e.is_of(package));
        k.checks_from_us = setup.examine.and_then(Examination::checks_from_us);
        k.begin_checks();
        k.starts_through_the_bootloader = setup.bootloader.map(|_| 0);
        Ok(k)
    }

    fn begin_checks(&mut self) {
        let Some(e) = self.examine.filter(|_| self.checks_from_us.is_some_and(|from| self.microseconds() >= from)) else { return };
        self.checks_from_us = None;
        e.begin(&mut self.m, self.examined_package);
    }

    pub fn hand_over(&mut self, image: Vec<u8>, stream_end: u32) -> Handover {
        Handover { image, kept: KEPT_OVER_THE_HANDOVER.map(|at| self.m.soc.read8(at)).collect(), stream_end }
    }

    pub fn loader(from: &Handover, flash: &[u8], setup: Setup) -> Keyboard {
        let mut m = Machine::from_image(vec![0xFF; 1 << 20], LOADER_HOME, &Options { user: true, ..Setup::default().options() });
        m.soc.set_board(Board::Smk37);
        m.soc.flash.jedec = setup.chip.unwrap_or(CHIP);
        m.soc.flash.load(flash);
        for (i, &b) in from.image.iter().enumerate() { m.soc.write8(LOADER_HOME + i as u32, b); }
        for (at, &b) in KEPT_OVER_THE_HANDOVER.zip(&from.kept) { m.soc.write8(at, b); }
        m.soc.write16(RESULT_OF_THE_START, 0);
        let key = fm1_soc::fwsc::flash_key(flash).unwrap_or(0) as u32;
        let context = [APPLICATION_ENTRY, APPLICATION_IN_FLASH, UPDATER_CLOCKS, key, 0, PRIVATE_PART_OF_THE_REQUEST];
        let clocks = [0, CRYSTAL_HZ, PROCESSOR_HZ, 0, 0, 0, 0, 0, 0, 0, 0, 0, RESET_BUTTON];
        for (i, &word) in context.iter().chain(&clocks).enumerate() { m.soc.write32(UPDATER_CONTEXT + 4 * i as u32, word); }
        m.cpu.regs[0] = UPDATER_CONTEXT;
        (m.cpu.sp, m.cpu.ssp) = (UPDATER_CONTEXT, UPDATER_CONTEXT);
        m.cpu.regs[1] = from.stream_end;
        m.soc.make_real(setup.reality, setup.flash_times);
        m.soc.usb_plug();
        Keyboard::around(m)
    }

    pub fn in_microseconds(&self, cycles: u64) -> u64 { (cycles as u128 * 1_000_000 / self.m.soc.periph.hz as u128) as u64 }
    pub fn cable(&mut self, plugged: bool) { if plugged { self.m.soc.usb_plug(); } else { self.m.soc.usb.cable = false; } }
    pub fn cable_pulled_and_controller_silent(&mut self) { self.m.soc.usb.pull_and_fall_silent(); }
    pub fn longest_turn(&self) -> LongestTurn {
        let t = &self.m.soc.turns;
        LongestTurn { ms: self.in_microseconds(t.longest) as f64 / 1000.0, ended_at_us: self.in_microseconds(t.longest_ended_at) }
    }
    pub fn microseconds(&self) -> u64 { self.in_microseconds(self.m.soc.periph.cycles) }

    pub fn run_until(&mut self, until_us: u64) -> Result<(), String> {
        while self.microseconds() < until_us {
            right_of_way::give();
            self.begin_checks();
            self.m.run(INSTRUCTIONS_A_LOOK).map_err(|why| format!("the keyboard halted at {} us: {why}", self.microseconds()))?;
            self.leave_the_rom()?;
            self.collect();
        }
        Ok(())
    }

    fn leave_the_rom(&mut self) -> Result<(), String> {
        let Some(starts) = self.starts_through_the_bootloader else { return Ok(()) };
        boot::answer_a_read_of_the_bootloader(&mut self.m);
        if starts > self.m.soc.resets || !boot::rom_waits(&self.m) { return Ok(()); }
        self.starts_through_the_bootloader = Some(self.m.soc.resets + 1);
        if starts > 0 && boot::download_mode_is_asked_for(&mut self.m) {
            self.download_mode_from_us = Some(self.microseconds());
            return Ok(());
        }
        boot::start(&mut self.m).map_err(|why| format!("the ROM starts nothing at {} us: {why}", self.microseconds()))
    }
    pub fn has_its_own_bootloader(&self) -> bool { self.starts_through_the_bootloader.is_some() }
    pub fn wait(&mut self, ms: u64) {
        if let Err(why) = self.run_until(self.microseconds() + ms * 1000) { panic!("{why}"); }
    }

    fn collect(&mut self) {
        let at_us = self.microseconds();
        if at_us < BEGUN_BY_US { self.m.soc.turns.forget(); }
        self.watch_flash(at_us);
        let empty = self.m.soc.usb.audio_empty.min(EMPTY_PACKETS_NOTED) as usize;
        while self.usb_empty_at.len() < empty { self.usb_empty_at.push(at_us); }
        self.m.soc.usb.events.clear();
        for bytes in self.m.soc.usb.midi_take() { self.heard.push(Heard { at_us, bytes }); }
        for (cycles, byte) in std::mem::take(&mut self.m.soc.periph.jack_out) {
            let at = self.in_microseconds(cycles);
            self.jack_heard.push((at, byte));
        }
        while let Some((cycles, bytes)) = self.m.soc.radio.central.from_keyboard.pop_front() {
            let at_us = self.in_microseconds(cycles);
            self.radio_heard.push(Heard { at_us, bytes });
        }
    }

    fn watch_flash(&mut self, at_us: u64) {
        let flash = &self.m.soc.flash;
        if flash.revision != self.flash_seen {
            self.flash_seen = flash.revision;
            for (at, was) in &self.guarded {
                if flash.mem[*at..at + SECTOR] != was[..] { self.touched.insert(*at); }
            }
        }
        let operations = flash.ops.wrapping_sub(self.flash_operations);
        if operations == 0 { return; }
        self.flash_operations = flash.ops;
        let changed: Vec<usize> = (0..flash.mem.len()).step_by(SECTOR).filter(|&at| flash.mem[at..at + SECTOR] != self.flash_was[at..at + SECTOR]).collect();
        for &at in &changed { self.flash_was[at..at + SECTOR].copy_from_slice(&flash.mem[at..at + SECTOR]); }
        if changed.is_empty() { self.writes.push(Write { at_us, sector: None, operations }); }
        for at in changed { self.writes.push(Write { at_us, sector: Some(at), operations }); }
    }

    pub fn guard(&mut self, from: usize, to: usize) {
        for at in (from..to).step_by(SECTOR) { self.guarded.push((at, self.m.soc.flash.mem[at..at + SECTOR].to_vec())); }
    }

    pub fn act(&mut self, action: Action) -> u64 {
        self.m.soc.periph.apply(&action);
        self.microseconds()
    }
    pub fn button(&mut self, which: u8, down: bool) -> u64 { self.act(Action::Key { id: smk::BTN0 + which, down }) }
    pub fn key(&mut self, which: u8, down: bool) -> u64 {
        if down { self.act(Action::Vel { us: KEY_TRAVEL_US }); }
        self.act(Action::Key { id: which, down })
    }
    pub fn send(&mut self, bytes: &[u8]) { self.m.soc.usb.midi_send(bytes); }
    pub fn flash(&self) -> Vec<u8> { self.m.soc.flash.mem.clone() }
    pub fn pads(&self) -> [u32; smk::NPAD] { self.m.soc.periph.smk.pads }
    pub fn starved(&self) -> u64 { self.m.soc.converter.missed }
    pub fn word(&mut self, at: u32) -> u32 { (0..4).fold(0, |v, i| v | (self.m.soc.read8(at + i) as u32) << (8 * i)) }

    pub fn forget(&mut self) {
        self.heard.clear();
        self.sound_from = self.m.soc.periph.audio.len();
    }
    pub fn take_sound(&mut self) -> Vec<i16> {
        self.sound_from = 0;
        std::mem::take(&mut self.m.soc.periph.audio)
    }
    pub fn loudest(&self) -> u32 { self.m.soc.periph.audio[self.sound_from..].iter().map(|s| s.unsigned_abs() as u32).max().unwrap_or(0) }

    pub fn ask(&mut self, command: u8, arguments: &[u8], ms: u64) -> Option<Vec<u8>> {
        self.forget();
        let head = [&EDITOR[..], &[command]].concat();
        self.send(&[&head[..], arguments, &[0xF7]].concat());
        for _ in 0..ms / 5 {
            self.wait(5);
            if let Some(reply) = self.heard.iter().find(|h| h.bytes.starts_with(&head)) { return Some(reply.bytes[5..reply.bytes.len() - 1].to_vec()); }
        }
        None
    }

    pub fn bluetooth_visible(&mut self) -> Result<Vec<u8>, String> {
        self.ask(COMMAND_BLUETOOTH, &[2, 1], 3000);
        self.ask(COMMAND_BLUETOOTH, &[1, 1], 10_000).ok_or_else(|| "the firmware does not answer the Bluetooth command".into())
    }

    pub fn statistics(&mut self, reset: bool) -> Vec<u32> {
        let answer = self.ask(COMMAND_STATISTICS, &[32 | reset as u8], 200).unwrap_or_default();
        answer.get(1..).unwrap_or(&[]).chunks(5).map(|c| c.iter().enumerate().fold(0u32, |v, (i, &b)| v | (b as u32) << (7 * i))).collect()
    }

    pub fn install_modules(&mut self, bundle: &[u8]) -> Result<usize, String> {
        let files = module_files(bundle)?;
        for (slot, file) in files.iter().enumerate() {
            let slot = slot as u8;
            let mut step = |arguments: Vec<u8>, ms: u64| match self.ask(COMMAND_MODULES, &arguments, ms) {
                Some(answer) if answer.first() == Some(&0) || arguments[0] == 3 => Ok(()),
                answer => Err(format!("module {slot}: {answer:?}")),
            };
            step([&[1, slot][..], &sevens(file.len(), 5)].concat(), 10_000)?;
            for (i, part) in file.chunks(256).enumerate() { step([&[2, slot][..], &sevens(i * 256, 3), &packed(part)].concat(), 10_000)?; }
            step(vec![3, slot], 30_000)?;
        }
        Ok(files.len())
    }
}

pub fn flash_with_modules(package: &[u8], bundle: &[u8]) -> Result<Vec<u8>, String> {
    let mut k = Keyboard::on(package, None, Setup::default())?;
    k.wait(SETTLED_AFTER_MS);
    k.install_modules(bundle)?;
    k.wait(3000);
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
