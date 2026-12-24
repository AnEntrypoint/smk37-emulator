use fm1_core::{Bus, Cpu};
use fm1_soc::fwsc::{crc16, flash_key, unmask};
use fm1_soc::machine::{Machine, BOOT_PARAMS};

const KEY_OF_THE_BOOT_AREA: u16 = 0xFFFF;
const HEAD: usize = 16;
const RECORD: usize = 32;
const RECORD_OF_THE_BOOTLOADER: usize = 0x20;
const RECORD_OF_THE_CONFIGURATION: usize = 0x40;
const CONTAINER: usize = 0xA0;
const SHORT_CONFIGURATION: usize = 0x3FA0;
const APPLICATION: usize = 0x4000;
const CHIP_KEY_AND_SUM: usize = 34;
const HOME: u32 = 0x01C0_2000;
const DESCRIPTOR: u32 = 0x01C0_1F00;
const ROM_WAITS: u32 = DESCRIPTOR + 16;
const DEVICE_PARAMETERS: u32 = DESCRIPTOR + 20;
const ROM_READS: u32 = DESCRIPTOR + 18;
const READ_MODE: u32 = DEVICE_PARAMETERS + 1;
const READS_A_RECORD: u8 = 1;
const ONLINE: u32 = 1;
const GOTO_ITSELF: [u8; 2] = [0xF7, 0x9F];
const BOOT_PARAMS_BYTES: u32 = 0x80;
const FLASH_WINDOW_DECIPHERS: u32 = 0x40300;
const STACK_OF_THE_ROM: u32 = DESCRIPTOR;
const REQUEST_TO_THE_ROM: u32 = 0x01C7_FD80;
const DOWNLOAD_MODE: &[u8] = b"usb_update_mode\0";

fn half(from: &[u8]) -> u16 { u16::from_le_bytes([from[0], from[1]]) }
fn word(from: &[u8]) -> u32 { u32::from_le_bytes([from[0], from[1], from[2], from[3]]) }

fn masked(container: &[u8]) -> Vec<u8> {
    let mut out = container.to_vec();
    let (head, payload) = out.split_at_mut(HEAD.min(container.len()));
    unmask(head, KEY_OF_THE_BOOT_AREA);
    unmask(payload, KEY_OF_THE_BOOT_AREA);
    out
}

fn payload_in(container: &[u8]) -> Result<&[u8], String> {
    if container.len() <= HEAD { return Err("the bootloader is shorter than its own head".into()); }
    let (head, payload) = container.split_at(HEAD);
    if crc16(&head[..14]) != half(&head[14..]) { return Err("the head of the bootloader has a wrong checksum".into()); }
    if half(head) != 1 || word(&head[4..]) != HOME || word(&head[8..]) as usize != HEAD { return Err(format!("the bootloader is not one image for {HOME:#010x}")); }
    let payload = payload.get(..half(&head[2..]) as usize).ok_or("the bootloader is cut short")?;
    if crc16(payload) != half(&head[12..]) { return Err("the bootloader has a wrong checksum".into()); }
    Ok(payload)
}

fn record(flash: &[u8], at: usize) -> Result<Vec<u8>, String> {
    let mut plain = flash.get(at..at + RECORD).ok_or("the flash has no boot area")?.to_vec();
    unmask(&mut plain, KEY_OF_THE_BOOT_AREA);
    if crc16(&plain[2..]) != half(&plain) { return Err(format!("the record at {at:#x} has a wrong checksum")); }
    Ok(plain)
}

fn point(flash: &mut [u8], at: usize, to: usize, data: &[u8]) -> Result<(), String> {
    let mut plain = record(flash, at)?;
    plain[2..4].copy_from_slice(&crc16(data).to_le_bytes());
    plain[4..8].copy_from_slice(&(to as u32).to_le_bytes());
    plain[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
    let sum = crc16(&plain[2..]);
    plain[..2].copy_from_slice(&sum.to_le_bytes());
    unmask(&mut plain, KEY_OF_THE_BOOT_AREA);
    flash[at..at + RECORD].copy_from_slice(&plain);
    Ok(())
}

fn short_configuration(flash: &[u8]) -> Result<Vec<u8>, String> {
    let from = word(&record(flash, RECORD_OF_THE_CONFIGURATION)?[4..]) as usize;
    let key = from.checked_add(CHIP_KEY_AND_SUM).and_then(|end| flash.get(from..end)).ok_or("the configuration lies outside the flash")?;
    if crc16(&key[..32]) != half(&key[32..]) { return Err("the chip key in the configuration has a wrong checksum".into()); }
    let mut out = key.to_vec();
    let numbers = [("OSC_FREQ", 24_000_000u32), ("SYS_CLK", 360_000_000), ("HSB_DIV", 1), ("LSB_DIV", 2)].map(|(name, n)| (name, n.to_le_bytes()));
    for (name, value) in std::iter::once(("OSC", *b"OSC0")).chain(numbers) {
        out.push(value.len() as u8);
        out.extend(name.as_bytes());
        out.push(0);
        out.extend(value);
    }
    Ok(out)
}

pub fn lay_into(flash: &mut [u8], container: &[u8]) -> Result<(), String> {
    let container = &container[..HEAD + payload_in(container)?.len()];
    if CONTAINER + container.len() > SHORT_CONFIGURATION { return Err(format!("the bootloader does not fit below {SHORT_CONFIGURATION:#x}")); }
    let configuration = short_configuration(flash)?;
    record(flash, RECORD_OF_THE_BOOTLOADER)?;
    flash[CONTAINER..APPLICATION].fill(0xFF);
    flash[CONTAINER..CONTAINER + container.len()].copy_from_slice(&masked(container));
    flash[SHORT_CONFIGURATION..SHORT_CONFIGURATION + configuration.len()].copy_from_slice(&configuration);
    point(flash, RECORD_OF_THE_BOOTLOADER, CONTAINER, container)?;
    point(flash, RECORD_OF_THE_CONFIGURATION, SHORT_CONFIGURATION, &configuration)
}

fn payload_the_rom_finds(flash: &[u8]) -> Result<Vec<u8>, String> {
    let record = record(flash, RECORD_OF_THE_BOOTLOADER)?;
    let (at, length) = (word(&record[4..]) as usize, word(&record[8..]) as usize);
    let stored = at.checked_add(length).and_then(|end| flash.get(at..end)).ok_or("the bootloader lies outside the flash")?;
    payload_in(&masked(stored)).map(<[u8]>::to_vec)
}

fn load(m: &mut Machine) -> Result<(), String> {
    let payload = payload_the_rom_finds(&m.soc.flash.mem)?;
    for (at, byte) in (HOME..).zip(payload) { m.soc.write8(at, byte); }
    Ok(())
}

pub fn install(m: &mut Machine, container: &[u8]) -> Result<(), String> {
    let mut flash = m.soc.flash.mem.to_vec();
    if !container.is_empty() { lay_into(&mut flash, container)?; }
    m.soc.p33.burn_key(flash_key(&flash).ok_or("the flash names no chip key")?);
    m.soc.write32(FLASH_WINDOW_DECIPHERS, 0);
    m.soc.restore_sector(0, &flash);
    for at in 0..BOOT_PARAMS_BYTES { m.soc.write8(BOOT_PARAMS + at, 0); }
    for (at, value) in (DESCRIPTOR..).step_by(4).zip([DEVICE_PARAMETERS, 0, ONLINE, ROM_READS]) { m.soc.write32(at, value); }
    for (at, byte) in [ROM_WAITS, ROM_READS].into_iter().flat_map(|from| (from..).zip(GOTO_ITSELF)) { m.soc.write8(at, byte); }
    m.soc.write32(DEVICE_PARAMETERS, 0);
    load(m)?;
    m.cpu.regs[0] = DESCRIPTOR;
    m.cpu.sp = STACK_OF_THE_ROM;
    m.cpu.user = false;
    m.cpu.pc = ROM_WAITS;
    Ok(())
}

pub fn download_mode_is_asked_for(m: &mut Machine) -> bool { (REQUEST_TO_THE_ROM..).zip(DOWNLOAD_MODE).all(|(at, byte)| m.soc.read8(at) == *byte) }

pub fn answer_a_read_of_the_bootloader(m: &mut Machine) {
    if m.cpu.pc != ROM_READS { return; }
    let [_, to, from, length] = [0, 1, 2, 3].map(|r| m.cpu.regs[r]);
    let mut bytes: Vec<u8> = m.soc.flash.mem.iter().skip(from as usize).take(length as usize).copied().collect();
    if m.soc.read8(READ_MODE) == READS_A_RECORD { unmask(&mut bytes, KEY_OF_THE_BOOT_AREA); }
    for (at, byte) in (to..).zip(bytes) { m.soc.write8(at, byte); }
    m.cpu.regs[0] = length;
    m.cpu.pc = m.cpu.rets;
}

pub fn rom_waits(m: &Machine) -> bool { m.cpu.pc == ROM_WAITS }

pub fn start(m: &mut Machine) -> Result<(), String> {
    load(m)?;
    if m.soc.resets > 0 { forget_compiled_code(m)?; }
    m.cpu.pc = HOME;
    Ok(())
}

fn forget_compiled_code(m: &mut Machine) -> Result<(), String> {
    let state = m.cpu.plain_state().ok_or("the processor is not at rest in the ROM")?;
    let old = std::mem::replace(&mut m.cpu, Cpu::new(ROM_WAITS));
    m.cpu.set_plain_state(&state);
    (m.cpu.core_id, m.cpu.insn_count) = (old.core_id, old.insn_count);
    (m.cpu.jit_on, m.cpu.no_ram_blocks, m.cpu.cost_model) = (old.jit_on, old.no_ram_blocks, old.cost_model);
    (m.cpu.profile, m.cpu.stop_checks) = (old.profile, old.stop_checks);
    m.cpu.timing = old.timing;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAKERS_CONFIGURATION: usize = 0x38D0;

    fn container(payload: &[u8]) -> Vec<u8> {
        let mut head = [&1u16.to_le_bytes()[..], &(payload.len() as u16).to_le_bytes(), &HOME.to_le_bytes(), &(HEAD as u32).to_le_bytes(), &crc16(payload).to_le_bytes()].concat();
        head.extend(crc16(&head).to_le_bytes());
        [&head, payload].concat()
    }

    fn sealed(mut plain: Vec<u8>) -> Vec<u8> {
        let sum = crc16(&plain[2..]);
        plain[..2].copy_from_slice(&sum.to_le_bytes());
        unmask(&mut plain, KEY_OF_THE_BOOT_AREA);
        plain
    }

    fn makers_flash() -> Vec<u8> {
        let mut flash = vec![0xFF; 1 << 20];
        let mut configuration = vec![0; RECORD];
        configuration[4..8].copy_from_slice(&(MAKERS_CONFIGURATION as u32).to_le_bytes());
        configuration[16..30].copy_from_slice(b"isd_config.ini");
        for (at, plain) in [(RECORD_OF_THE_BOOTLOADER, vec![0; RECORD]), (RECORD_OF_THE_CONFIGURATION, configuration)] { flash[at..at + RECORD].copy_from_slice(&sealed(plain)); }
        let key: Vec<u8> = (0..32).collect();
        flash[MAKERS_CONFIGURATION..MAKERS_CONFIGURATION + 32].copy_from_slice(&key);
        flash[MAKERS_CONFIGURATION + 32..MAKERS_CONFIGURATION + CHIP_KEY_AND_SUM].copy_from_slice(&crc16(&key).to_le_bytes());
        flash
    }

    #[test]
    fn the_rom_finds_the_bootloader_that_was_laid_and_the_key_stays() {
        let mut flash = makers_flash();
        let (key, payload) = (flash_key(&flash), (0..14_657).map(|i| (i * 7) as u8).collect::<Vec<u8>>());
        lay_into(&mut flash, &container(&payload)).unwrap();
        assert_eq!(payload_the_rom_finds(&flash).unwrap(), payload);
        assert!(key.is_some() && flash_key(&flash) == key);
        assert_ne!(flash[CONTAINER..CONTAINER + HEAD], container(&payload)[..HEAD]);
        assert_eq!(short_configuration(&flash).unwrap().len(), APPLICATION - SHORT_CONFIGURATION);
        let once = flash.clone();
        lay_into(&mut flash, &container(&payload)).unwrap();
        assert!(flash == once);
    }

    #[test]
    fn a_damaged_or_too_large_bootloader_is_refused_and_the_flash_stays() {
        let mut damaged = container(&[1, 2, 3, 4]);
        damaged[17] ^= 1;
        let mut head = container(&[1, 2, 3, 4]);
        head[2] ^= 1;
        let mut flash = makers_flash();
        for wrong in [damaged, head, container(&[0; 0x3F00]), vec![], container(&[1; 40])[..30].to_vec()] { assert!(lay_into(&mut flash, &wrong).is_err()); }
        assert!(flash == makers_flash());
        lay_into(&mut flash, &container(&[1, 2, 3, 4])).unwrap();
        flash[CONTAINER + HEAD] ^= 1;
        assert!(payload_the_rom_finds(&flash).is_err());
    }
}
