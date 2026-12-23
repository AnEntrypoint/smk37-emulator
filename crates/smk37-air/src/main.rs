use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const MIDI_SERVICE: &str = "03b80e5a-ede8-4b33-a751-6ce34ec4c700";
const MIDI_CHARACTERISTIC: &str = "7772e5db-3868-4112-a1a9-f2669d106bf3";
const APPLICATION: &str = "/smk37";
const SERVICE: &str = "/smk37/service";
const CHARACTERISTIC: &str = "/smk37/service/midi";
const ADVERTISEMENT: &str = "/smk37/advertisement";
const ATTRIBUTE_HEADER: u16 = 3;

#[derive(Default)]
struct Air { notify: Option<(OwnedFd, u16)>, write: Option<OwnedFd> }

type Shared = Arc<(Mutex<Air>, Condvar)>;

struct Service;
#[zbus::interface(name = "org.bluez.GattService1")]
impl Service {
    #[zbus(property, name = "UUID")]
    fn uuid(&self) -> &str { MIDI_SERVICE }
    #[zbus(property)]
    fn primary(&self) -> bool { true }
}

struct Midi(Shared);

fn packet_pair() -> zbus::fdo::Result<(OwnedFd, OwnedFd)> {
    let mut ends = [0i32; 2];
    if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, ends.as_mut_ptr()) } != 0 {
        return Err(zbus::fdo::Error::Failed(std::io::Error::last_os_error().to_string()));
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) })
}

fn mtu_of(options: &HashMap<String, OwnedValue>) -> u16 { options.get("mtu").and_then(|v| u16::try_from(v).ok()).unwrap_or(23) }

#[zbus::interface(name = "org.bluez.GattCharacteristic1")]
impl Midi {
    #[zbus(property, name = "UUID")]
    fn uuid(&self) -> &str { MIDI_CHARACTERISTIC }
    #[zbus(property)]
    fn service(&self) -> OwnedObjectPath { ObjectPath::from_static_str_unchecked(SERVICE).into() }
    #[zbus(property)]
    fn flags(&self) -> Vec<&str> { vec!["read", "write-without-response", "notify"] }
    #[zbus(property)]
    fn notify_acquired(&self) -> bool { self.0 .0.lock().unwrap().notify.is_some() }
    #[zbus(property)]
    fn write_acquired(&self) -> bool { self.0 .0.lock().unwrap().write.is_some() }
    fn read_value(&self, _options: HashMap<String, OwnedValue>) -> Vec<u8> { vec![] }
    fn acquire_notify(&self, options: HashMap<String, OwnedValue>) -> zbus::fdo::Result<(zbus::zvariant::OwnedFd, u16)> {
        let (ours, theirs) = packet_pair()?;
        let mtu = mtu_of(&options);
        self.0 .0.lock().unwrap().notify = Some((ours, mtu));
        self.0 .1.notify_all();
        println!("the other side listens, attribute MTU {mtu}");
        Ok((theirs.into(), mtu))
    }
    fn acquire_write(&self, options: HashMap<String, OwnedValue>) -> zbus::fdo::Result<(zbus::zvariant::OwnedFd, u16)> {
        let (ours, theirs) = packet_pair()?;
        self.0 .0.lock().unwrap().write = Some(ours);
        self.0 .1.notify_all();
        Ok((theirs.into(), mtu_of(&options)))
    }
}

struct Advertisement(String);
#[zbus::interface(name = "org.bluez.LEAdvertisement1")]
impl Advertisement {
    #[zbus(property, name = "Type")]
    fn kind(&self) -> &str { "peripheral" }
    #[zbus(property, name = "ServiceUUIDs")]
    fn service_uuids(&self) -> Vec<&str> { vec![MIDI_SERVICE] }
    #[zbus(property)]
    fn local_name(&self) -> &str { &self.0 }
    fn release(&self) {}
}

fn send(fd: &OwnedFd, packet: &[u8]) -> bool {
    unsafe { libc::send(fd.as_raw_fd(), packet.as_ptr().cast(), packet.len(), libc::MSG_NOSIGNAL) == packet.len() as isize }
}

fn receive(fd: &OwnedFd, buffer: &mut [u8]) -> Option<usize> {
    let n = unsafe { libc::recv(fd.as_raw_fd(), buffer.as_mut_ptr().cast(), buffer.len(), 0) };
    (n > 0).then_some(n as usize)
}

fn gone(fd: &OwnedFd) -> bool {
    let mut look = libc::pollfd { fd: fd.as_raw_fd(), events: 0, revents: 0 };
    unsafe { libc::poll(&mut look, 1, 0) > 0 && look.revents & (libc::POLLHUP | libc::POLLERR) != 0 }
}

struct Radio { bus: Connection, adapter: String, name: Option<String> }

impl Radio {
    fn manager(&self, interface: &'static str) -> zbus::Result<Proxy<'_>> { Proxy::new(&self.bus, "org.bluez", self.adapter.as_str(), interface) }

    fn open(adapter: &str, air: &Shared) -> Result<Radio, String> {
        let said = |e: zbus::Error| format!("BlueZ: {e}");
        let bus = Connection::system().map_err(said)?;
        let radio = Radio { bus, adapter: format!("/org/bluez/{adapter}"), name: None };
        let known: Vec<String> = radio.manager("org.bluez.Adapter1").and_then(|p| p.get_property("UUIDs")).map_err(said)?;
        if known.iter().any(|u| u.eq_ignore_ascii_case(MIDI_SERVICE)) {
            return Err("another program on this computer already offers a Bluetooth MIDI service (PipeWire does); an MC-420 would find that one first, so it has to be off during the test".into());
        }
        let bus = radio.bus.clone();
        let server = bus.object_server();
        server.at(APPLICATION, zbus::fdo::ObjectManager).map_err(said)?;
        server.at(SERVICE, Service).map_err(said)?;
        server.at(CHARACTERISTIC, Midi(air.clone())).map_err(said)?;
        let none: HashMap<&str, Value> = HashMap::new();
        let path = ObjectPath::try_from(APPLICATION).unwrap();
        radio.manager("org.bluez.GattManager1").and_then(|p| p.call::<_, _, ()>("RegisterApplication", &(path, none))).map_err(said)?;
        Ok(radio)
    }

    fn call_itself(&mut self, name: &str) -> zbus::Result<()> {
        if self.name.as_deref() == Some(name) { return Ok(()); }
        let path = ObjectPath::try_from(ADVERTISEMENT).unwrap();
        if self.name.take().is_some() {
            self.manager("org.bluez.LEAdvertisingManager1")?.call::<_, _, ()>("UnregisterAdvertisement", &(path.clone(),))?;
            self.bus.object_server().remove::<Advertisement, _>(ADVERTISEMENT)?;
        }
        self.bus.object_server().at(ADVERTISEMENT, Advertisement(name.into()))?;
        let none: HashMap<&str, Value> = HashMap::new();
        self.manager("org.bluez.LEAdvertisingManager1")?.call::<_, _, ()>("RegisterAdvertisement", &(path, none))?;
        println!("on the air as {name}");
        self.name = Some(name.into());
        Ok(())
    }
}

fn offer(from: &mut impl BufRead) -> Option<(u64, String)> {
    let (mut token, mut link) = (String::new(), String::new());
    from.read_line(&mut token).ok()?;
    from.read_line(&mut link).ok()?;
    let mut words = link.trim_end().splitn(4, ' ');
    (words.next()? == "link").then_some(())?;
    let interval: u64 = words.next()?.parse().ok()?;
    words.next()?;
    Some((interval, words.next()?.to_string()))
}

fn carry(caller: TcpStream, radio: &mut Radio, air: &Shared) -> Option<()> {
    caller.set_nodelay(true).ok()?;
    let mut from = BufReader::new(caller.try_clone().ok()?);
    let (interval, name) = offer(&mut from)?;
    radio.call_itself(&name).map_err(|e| println!("BlueZ: {e}")).ok()?;
    let (lock, changed) = (&air.0, &air.1);
    let mut state = lock.lock().unwrap();
    if state.notify.as_ref().is_some_and(|(fd, _)| gone(fd)) { *state = Air::default(); }
    let (state, late) = changed.wait_timeout_while(state, Duration::from_secs(4), |a| a.notify.is_none()).unwrap();
    if late.timed_out() { return None; }
    let (out, mtu) = state.notify.as_ref().map(|(fd, mtu)| (fd.try_clone().unwrap(), *mtu))?;
    drop(state);
    let mut to = caller.try_clone().ok()?;
    to.write_all(format!("ok {} {}\n", interval * 1250, mtu - ATTRIBUTE_HEADER).as_bytes()).ok()?;
    let returning = (air.clone(), caller.try_clone().ok()?);
    std::thread::spawn(move || {
        let (air, mut to) = returning;
        let state = air.1.wait_while(air.0.lock().unwrap(), |a| a.write.is_none() && a.notify.is_some()).unwrap();
        let written = state.write.as_ref().and_then(|fd| fd.try_clone().ok());
        drop(state);
        let mut packet = [0u8; 517];
        while let Some(n) = written.as_ref().and_then(|fd| receive(fd, &mut packet)) {
            if to.write_all(&[&(n as u16).to_be_bytes()[..], &packet[..n]].concat()).is_err() { return; }
        }
        let _ = to.shutdown(std::net::Shutdown::Both);
    });
    let mut size = [0u8; 2];
    while from.read_exact(&mut size).is_ok() {
        let mut packet = vec![0; u16::from_be_bytes(size) as usize];
        if from.read_exact(&mut packet).is_err() || !send(&out, &packet) { break; }
    }
    let _ = caller.shutdown(std::net::Shutdown::Both);
    *lock.lock().unwrap() = Air::default();
    changed.notify_all();
    println!("the link is over");
    Some(())
}

fn main() {
    let words: Vec<String> = std::env::args().collect();
    let port = words.get(1).and_then(|w| w.parse().ok()).unwrap_or(9403);
    let adapter = words.get(2).map_or("hci0", String::as_str);
    let air = Shared::default();
    let door = TcpListener::bind(("127.0.0.1", port)).expect("the port is taken");
    let mut radio = match Radio::open(adapter, &air) {
        Ok(radio) => radio,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
    };
    println!("waiting for the emulator on 127.0.0.1:{port}");
    for caller in door.incoming().flatten() { carry(caller, &mut radio, &air); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_emulators_offer_is_read() {
        assert_eq!(offer(&mut "t\nlink 9 247 Melodee 9A1C\n".as_bytes()), Some((9, "Melodee 9A1C".into())));
        assert_eq!(offer(&mut "t\nhello\n".as_bytes()), None);
    }

    #[test]
    fn packets_keep_their_edges() {
        let (a, b) = packet_pair().unwrap();
        assert!(send(&a, &[1, 2, 3]) && send(&a, &[4]));
        let mut buffer = [0; 16];
        assert_eq!((receive(&b, &mut buffer), receive(&b, &mut buffer)), (Some(3), Some(1)));
        assert!(!gone(&b));
        drop(a);
        assert!(gone(&b));
    }
}
