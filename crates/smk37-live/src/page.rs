use crate::keyboard::contact_gap_us;
use crate::session::Session;
use fm1_soc::{smk, Action};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::{Message, WebSocket};

const HTML: &str = include_str!("page.html");
const SCREEN: u8 = 1;
const SOUND: u8 = 2;
const PICTURE_EVERY: Duration = Duration::from_millis(33);
const STATE_EVERY: Duration = Duration::from_millis(50);
const SOUND_SAMPLES: usize = 882;
const AUDIO_KEPT: usize = 44_118 * 2 * 4;

pub struct Page {
    pub port: u16,
    door: TcpListener,
    seats: Vec<Seat>,
    sound_from: usize,
}

struct Seat { socket: WebSocket<TcpStream>, screen: Option<u64>, picture_at: Instant, state_at: Instant, state: String, open: bool }

fn local(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    matches!(name, "127.0.0.1" | "localhost")
}

fn head_of(stream: &TcpStream) -> Option<String> {
    let mut buffer = [0u8; 8192];
    let until = Instant::now() + Duration::from_millis(300);
    while Instant::now() < until {
        let n = stream.peek(&mut buffer).ok()?;
        let text = String::from_utf8_lossy(&buffer[..n]).into_owned();
        if text.contains("\r\n\r\n") { return Some(text); }
        if n == 0 { return None; }
        std::thread::sleep(Duration::from_millis(2));
    }
    None
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
}

fn welcome(stream: TcpStream) -> Option<WebSocket<TcpStream>> {
    stream.set_nodelay(true).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    let head = head_of(&stream)?;
    let host = header(&head, "host").unwrap_or("").to_string();
    let mut stream = stream;
    if !local(&host) {
        let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return None;
    }
    if header(&head, "upgrade").is_none() {
        let mut taken = vec![0; head.len()];
        let _ = stream.read(&mut taken);
        let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{HTML}", HTML.len()).as_bytes());
        let _ = stream.shutdown(Shutdown::Write);
        return None;
    }
    let own = [format!("http://{host}")];
    let check = |request: &Request, response: Response| {
        let origin = request.headers().get("origin").and_then(|o| o.to_str().ok());
        if origin.is_some_and(|o| !own.iter().any(|w| w == o)) { return Err(ErrorResponse::new(Some("another page".into()))); }
        Ok(response)
    };
    let mut socket = tungstenite::accept_hdr(stream, check).ok()?;
    socket.get_mut().set_nonblocking(true).ok()?;
    Some(socket)
}

impl Page {
    pub fn open(port: u16) -> Result<Page, String> {
        let door = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("port {port}: {e}"))?;
        door.set_nonblocking(true).map_err(|e| e.to_string())?;
        let port = door.local_addr().map_err(|e| e.to_string())?.port();
        Ok(Page { port, door, seats: vec![], sound_from: 0 })
    }

    pub fn serve(&mut self, session: &mut Session) {
        if let Ok((stream, _)) = self.door.accept() {
            let _ = stream.set_nonblocking(false);
            if let Some(socket) = welcome(stream) {
                let now = Instant::now();
                self.seats.push(Seat { socket, screen: None, picture_at: now, state_at: now, state: String::new(), open: true });
            }
        }
        for seat in &mut self.seats { seat.listen(session); }
        let audio = &session.k.m.soc.periph.audio;
        let sound = if audio.len() >= self.sound_from + SOUND_SAMPLES {
            let bytes: Vec<u8> = std::iter::once(SOUND).chain(audio[self.sound_from..].iter().flat_map(|s| s.to_le_bytes())).collect();
            self.sound_from = audio.len();
            Some(bytes)
        } else { None };
        if audio.len() > AUDIO_KEPT {
            session.k.m.soc.periph.audio.clear();
            self.sound_from = 0;
        }
        for seat in &mut self.seats { seat.tell(session, sound.as_deref()); }
        self.seats.retain(|s| s.open);
    }
}

impl Seat {
    fn listen(&mut self, session: &mut Session) {
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => { if let Ok(value) = serde_json::from_str::<Value>(&text) { play(session, &value); } }
                Ok(Message::Close(_)) => self.open = false,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(_) => { self.open = false; return; }
            }
        }
    }

    fn give(&mut self, message: Message) {
        match self.socket.send(message) {
            Ok(()) => {}
            Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => self.open = false,
        }
    }

    fn tell(&mut self, session: &mut Session, sound: Option<&[u8]>) {
        let now = Instant::now();
        if let Some(sound) = sound { self.give(Message::Binary(sound.to_vec())); }
        if now >= self.picture_at {
            self.picture_at = now + PICTURE_EVERY;
            let picture = &session.k.m.soc.lcd.fb;
            let sum = picture.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &p| (h ^ p as u64).wrapping_mul(0x100_0000_01b3));
            if self.screen != Some(sum) {
                self.screen = Some(sum);
                let bytes = std::iter::once(SCREEN).chain(picture.iter().flat_map(|p| (*p as u16).to_le_bytes())).collect();
                self.give(Message::Binary(bytes));
            }
        }
        if now >= self.state_at {
            self.state_at = now + STATE_EVERY;
            let state = state(session).to_string();
            if state != self.state {
                self.give(Message::Text(state.clone()));
                self.state = state;
            }
        }
    }
}

fn state(session: &mut Session) -> Value {
    let (sent, received) = session.tie.as_ref().map_or((0, 0), |t| t.counts());
    let pace = &session.pace;
    let central = &session.k.m.soc.radio.central;
    json!({
        "pads": session.k.m.soc.periph.smk.pads.to_vec(),
        "lamps": session.k.m.soc.periph.smk.led_peek().iter().map(|l| (l * 20.0).round() / 20.0).collect::<Vec<f32>>(),
        "speed": (pace.speed * 100.0).round(),
        "lost": pace.time_lost_ms.round(),
        "slips": pace.slips,
        "radio": format!("{:?}", central.stage),
        "name": central.name,
        "linked": session.linked(),
        "sent": sent,
        "received": received,
        "trouble": session.trouble(),
    })
}

fn play(session: &mut Session, value: &Value) {
    let number = |name: &str| value.get(name).and_then(Value::as_i64);
    let k = &mut session.k;
    if let Some(key) = number("key").filter(|k| (0..smk::BTN0 as i64 + 18).contains(k)) {
        let down = value["down"].as_bool().unwrap_or(false);
        if let Some(velocity) = number("velocity") { k.act(Action::Vel { us: contact_gap_us(velocity.clamp(1, 127) as u8) }); }
        k.act(Action::Key { id: key as u8, down });
    }
    if let Some(knob) = number("knob").filter(|k| (0..8).contains(k)) {
        k.act(Action::Enc { enc: knob as u8, clicks: number("clicks").unwrap_or(0).clamp(-48, 48) as i32 });
    }
    if let Some(analog) = number("analog").filter(|a| (0..24).contains(a)) {
        k.act(Action::Adc { ch: analog as u8, value: number("value").unwrap_or(0).clamp(0, 1023) as u16 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_computer_by_address_is_served() {
        assert!(local("127.0.0.1:8037") && local("localhost:8037"));
        assert!(!local("evil.example:8037") && !local(""));
    }
}
