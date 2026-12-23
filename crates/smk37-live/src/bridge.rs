use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::Duration;

pub struct Mc420 {
    out: TcpStream,
    packets: Receiver<Vec<u8>>,
    pub interval_us: u64,
    pub largest: usize,
    pub sent: u64,
    pub received: u64,
}

pub enum News { Packet(Vec<u8>), Nothing, Closed }

impl Mc420 {
    pub fn call(address: &str, token: &str, interval_units: u16, attribute_mtu: u16, name: &str) -> Result<Mc420, String> {
        let said = |e: std::io::Error| format!("{address}: {e}");
        let mut out = TcpStream::connect(address).map_err(said)?;
        out.set_nodelay(true).map_err(said)?;
        out.set_read_timeout(Some(Duration::from_secs(5))).map_err(said)?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        out.write_all(format!("{token}\nlink {interval_units} {attribute_mtu} {name}\n").as_bytes()).map_err(said)?;
        let mut from = BufReader::new(out.try_clone().map_err(said)?);
        let mut answer = String::new();
        from.read_line(&mut answer).map_err(said)?;
        let words: Vec<&str> = answer.split_whitespace().collect();
        let (Some(&"ok"), Some(interval_us), Some(largest)) = (words.first(), words.get(1).and_then(|w| w.parse().ok()), words.get(2).and_then(|w| w.parse().ok())) else {
            return Err("the MC-420 closed the connection: is its lab switch on and the token right?".into());
        };
        out.set_read_timeout(None).map_err(said)?;
        let (give, packets) = channel();
        std::thread::spawn(move || {
            let mut size = [0u8; 2];
            while from.read_exact(&mut size).is_ok() {
                let mut packet = vec![0; u16::from_be_bytes(size) as usize];
                if from.read_exact(&mut packet).is_err() || give.send(packet).is_err() { break; }
            }
        });
        Ok(Mc420 { out, packets, interval_us, largest, sent: 0, received: 0 })
    }

    pub fn send(&mut self, packet: &[u8]) -> Result<(), String> {
        let framed = [&(packet.len() as u16).to_be_bytes()[..], packet].concat();
        self.sent += 1;
        self.out.write_all(&framed).map_err(|e| e.to_string())
    }

    pub fn news(&mut self) -> News {
        match self.packets.try_recv() {
            Ok(packet) => {
                self.received += 1;
                News::Packet(packet)
            }
            Err(TryRecvError::Empty) => News::Nothing,
            Err(TryRecvError::Disconnected) => News::Closed,
        }
    }
}

impl Drop for Mc420 {
    fn drop(&mut self) { let _ = self.out.shutdown(std::net::Shutdown::Both); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn packets_cross_whole_in_both_directions_and_a_closed_door_is_told() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = door.local_addr().unwrap().to_string();
        let other_end = std::thread::spawn(move || {
            let (stream, _) = door.accept().unwrap();
            let mut from = BufReader::new(stream.try_clone().unwrap());
            let mut lines = [String::new(), String::new()];
            for line in &mut lines { from.read_line(line).unwrap(); }
            let mut to = stream;
            to.write_all(b"ok 11250 244\n\0\x05\x80\x80\x90").unwrap();
            std::thread::sleep(Duration::from_millis(20));
            to.write_all(b"\x3c\x64").unwrap();
            let mut packet = [0u8; 5];
            from.read_exact(&mut packet).unwrap();
            (lines, packet)
        });
        let mut link = Mc420::call(&address, "word", 9, 247, "SMK-37 Lab").unwrap();
        assert_eq!((link.interval_us, link.largest), (11250, 244));
        link.send(&[0x80, 0x81, 0xF8]).unwrap();
        let (lines, packet) = other_end.join().unwrap();
        assert_eq!(lines, ["word\n", "link 9 247 SMK-37 Lab\n"]);
        assert_eq!(packet, [0, 3, 0x80, 0x81, 0xF8]);
        let mut got = vec![];
        loop {
            match link.news() {
                News::Packet(p) => got.push(p),
                News::Nothing => std::thread::sleep(Duration::from_millis(1)),
                News::Closed => break,
            }
        }
        assert_eq!(got, [vec![0x80, 0x80, 0x90, 0x3C, 0x64]]);
    }
}
