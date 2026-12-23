use std::ffi::c_int;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::sync::mpsc::Sender;

const SEQUENCER: &str = "/dev/snd/seq";
const NAME: &[u8] = b"SMK-37 emulator";
const NOT_PLAYED: [&str; 5] = ["Midi Through", "VirMIDI", "Virtual Raw MIDI", "Scarlett", "PipeWire"];
const CAN_READ: u32 = 1 | 1 << 5;
const CAN_WRITE: u32 = 1 << 1 | 1 << 6;
const IS_MIDI_APPLICATION: u32 = 1 << 1 | 1 << 20;
const IS_HARDWARE: u32 = 1 << 16;
const EVENT: usize = 28;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Address { client: u8, port: u8 }

#[repr(C)]
struct Port {
    address: Address, name: [u8; 64], capability: u32, kind: u32, channels: c_int, midi_voices: c_int, synth_voices: c_int, readers: c_int, writers: c_int,
    kernel: usize, flags: u32, time_queue: u8, direction: u8, group: u8, reserved: [u8; 57],
}

#[repr(C)]
struct Client {
    client: c_int, kind: c_int, name: [u8; 64], filter: u32, multicast: [u8; 8], events: [u8; 32], ports: c_int, lost: c_int, card: c_int, pid: c_int, version: u32, groups: u32, reserved: [u8; 48],
}

#[repr(C)]
struct Subscription { sender: Address, receiver: Address, voices: u32, flags: u32, queue: u8, pad: [u8; 3], reserved: [u8; 64] }

const fn request(direction: u64, number: u64, size: usize) -> u64 { direction << 30 | (size as u64) << 16 | (b'S' as u64) << 8 | number }
const CLIENT_ID: u64 = request(2, 0x01, 4);
const NAME_CLIENT: u64 = request(1, 0x11, std::mem::size_of::<Client>());
const ASK_CLIENT: u64 = request(3, 0x10, std::mem::size_of::<Client>());
const CREATE_PORT: u64 = request(3, 0x20, std::mem::size_of::<Port>());
const SUBSCRIBE: u64 = request(1, 0x30, std::mem::size_of::<Subscription>());
const NEXT_CLIENT: u64 = request(3, 0x51, std::mem::size_of::<Client>());
const NEXT_PORT: u64 = request(3, 0x52, std::mem::size_of::<Port>());

fn call<T>(door: &File, number: u64, about: &mut T) -> bool { unsafe { libc::ioctl(door.as_raw_fd(), number as _, about as *mut T) >= 0 } }
fn empty<T>() -> T { unsafe { std::mem::zeroed() } }
fn text(from: &[u8]) -> String { String::from_utf8_lossy(from.split(|b| *b == 0).next().unwrap_or(&[])).into_owned() }

pub fn message(event: &[u8]) -> Option<Vec<u8>> {
    let (kind, data) = (event[0], &event[16..]);
    let (channel, value) = (data[0] & 15, i32::from_le_bytes(data[8..12].try_into().ok()?));
    Some(match kind {
        6 => vec![0x90 | channel, data[1] & 127, data[2] & 127],
        7 => vec![0x80 | channel, data[1] & 127, data[2] & 127],
        10 => vec![0xB0 | channel, data[4] & 127, value as u8 & 127],
        13 => { let bend = (value + 8192).clamp(0, 16383); vec![0xE0 | channel, (bend & 127) as u8, (bend >> 7) as u8] }
        _ => return None,
    })
}

pub fn listen(only: Option<&str>, give: Sender<Vec<u8>>) -> Result<Vec<String>, String> {
    let mut door = OpenOptions::new().read(true).write(true).open(SEQUENCER).map_err(|e| format!("{SEQUENCER}: {e}"))?;
    let mut me: c_int = 0;
    if !call(&door, CLIENT_ID, &mut me) { return Err("the MIDI sequencer gives no client".into()); }
    let mut own: Client = empty();
    own.client = me;
    call(&door, ASK_CLIENT, &mut own);
    own.name = [0; 64];
    own.name[..NAME.len()].copy_from_slice(NAME);
    call(&door, NAME_CLIENT, &mut own);
    let mut port: Port = empty();
    port.address.client = me as u8;
    port.name[..NAME.len()].copy_from_slice(NAME);
    port.capability = CAN_WRITE;
    port.kind = IS_MIDI_APPLICATION;
    port.channels = 16;
    if !call(&door, CREATE_PORT, &mut port) { return Err("the MIDI sequencer gives no port".into()); }
    let mut connected = vec![];
    let mut client: Client = empty();
    client.client = -1;
    while call(&door, NEXT_CLIENT, &mut client) {
        if client.client == me { continue; }
        let owner = text(&client.name);
        let mut other: Port = empty();
        other.address = Address { client: client.client as u8, port: 255 };
        while call(&door, NEXT_PORT, &mut other) {
            let name = text(&other.name);
            let wanted = match only {
                Some(part) => format!("{owner} {name}").to_lowercase().contains(&part.to_lowercase()),
                None => other.kind & IS_HARDWARE != 0 && !NOT_PLAYED.iter().any(|n| owner.contains(n) || name.contains(n)),
            };
            if !wanted || other.capability & CAN_READ != CAN_READ { continue; }
            let mut tie: Subscription = empty();
            tie.sender = other.address;
            tie.receiver = port.address;
            if call(&door, SUBSCRIBE, &mut tie) { connected.push(name); }
        }
    }
    std::thread::spawn(move || {
        let mut bytes = [0u8; EVENT * 64];
        while let Ok(got) = door.read(&mut bytes) {
            for event in bytes[..got].chunks_exact(EVENT) {
                if let Some(message) = message(event) { if give.send(message).is_err() { return; } }
            }
        }
    });
    Ok(connected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structures_have_the_sizes_of_the_kernels_interface() {
        assert_eq!((std::mem::size_of::<Port>(), std::mem::size_of::<Client>(), std::mem::size_of::<Subscription>()), (168, 188, 80));
    }

    #[test]
    fn events_become_messages() {
        let mut event = [0u8; EVENT];
        event[0] = 6;
        event[16..19].copy_from_slice(&[9, 36, 100]);
        assert_eq!(message(&event), Some(vec![0x99, 36, 100]));
        event[0] = 13;
        event[24..28].copy_from_slice(&0i32.to_le_bytes());
        assert_eq!(message(&event), Some(vec![0xE9, 0, 64]));
        event[0] = 36;
        assert_eq!(message(&event), None);
    }
}
