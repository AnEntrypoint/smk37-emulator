use std::collections::VecDeque;

const MIDI_SERVICE: u128 = 0x03B80E5A_EDE8_4B33_A751_6CE34EC4C700;
const MIDI_CHARACTERISTIC: u128 = 0x7772E5DB_3868_4112_A1A9_F2669D106BF3;
const OUR_ADDRESS: [u8; 6] = [0x20, 0x04, 0x4C, 0x4D, 0x02, 0xC2];
const ACCESS_ADDRESS: u32 = 0x50C2_36A6;
const CHECKSUM_START: u32 = 0x19_83AE;
const HOP: u8 = 9;
const SUPERVISION_US: u64 = 5_000_000;
const ESTABLISHMENT_EVENTS: u32 = 6;
const UPDATE_AFTER_EVENTS: u16 = 8;
const CHANNEL_ATTRIBUTES: u16 = 4;
const CHANNEL_SIGNALLING: u16 = 5;
const CHANNEL_SECURITY: u16 = 6;
const SHORTEST_PAYLOAD: usize = 27;
const LONGEST_PAYLOAD: usize = 251;
const PACKETS_AN_EVENT: u32 = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataPacket {
    pub kind: u8,
    pub sequence: bool,
    pub next_expected: bool,
    pub more: bool,
    pub payload: Vec<u8>,
}

impl DataPacket {
    pub fn header_byte(&self) -> u8 {
        self.kind | (self.next_expected as u8) << 2 | (self.sequence as u8) << 3 | (self.more as u8) << 4
    }
}

pub enum AdvertisingReply { Nothing, ScanRequest(Vec<u8>), Connect(Vec<u8>) }

pub struct Heard {
    pub access_address: u32,
    pub checksum_start: u32,
    pub channel: u8,
    pub packet: DataPacket,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Resting,
    Listening,
    Connecting,
    Asking(&'static str),
    Ready,
}

#[derive(Clone, Copy, Debug)]
struct Update { instant: u16, interval: u16, offset: u16 }

pub struct Central {
    pub wants: bool,
    pub interval: u16,
    pub longest_attribute: u16,
    pub loss: f64,
    pub clock_error_ppm: i64,
    pub stage: Stage,
    pub name: String,
    pub keyboard_address: Option<[u8; 6]>,
    pub agreed_attribute: u16,
    pub from_keyboard: VecDeque<(u64, Vec<u8>)>,
    pub to_keyboard: VecDeque<Vec<u8>>,
    pub history: Vec<String>,
    hz: u64,
    random_address: bool,
    scanned: bool,
    current_interval: u16,
    anchor: u64,
    counter: u16,
    unmapped: u32,
    update: Option<Update>,
    sequence: bool,
    expected: bool,
    in_flight: Option<(u8, Vec<u8>)>,
    outgoing: VecDeque<(u8, Vec<u8>)>,
    partial: Vec<u8>,
    last_heard: u64,
    event_answered: bool,
    packets: u32,
    silent: u32,
    payload_limit: usize,
    service: (u16, u16),
    value: u16,
    notify: u16,
}

impl Default for Central {
    fn default() -> Self {
        Central {
            wants: false, interval: 9, longest_attribute: 247, loss: 0.0, clock_error_ppm: 20, stage: Stage::Resting,
            name: String::new(), keyboard_address: None, agreed_attribute: 23, from_keyboard: VecDeque::new(),
            to_keyboard: VecDeque::new(), history: vec![], hz: 0, random_address: true, scanned: false, current_interval: 9,
            anchor: 0, counter: 0, unmapped: 0, update: None, sequence: false, expected: false, in_flight: None,
            outgoing: VecDeque::new(), partial: vec![], last_heard: 0, event_answered: false, packets: 0, silent: 0,
            payload_limit: SHORTEST_PAYLOAD, service: (0, 0), value: 0, notify: 0,
        }
    }
}

impl Central {
    pub fn set_clock(&mut self, hz: u64) { self.hz = hz; }

    pub fn connect(&mut self, interval: u16, longest_attribute: u16) {
        self.wants = true;
        self.interval = interval;
        self.longest_attribute = longest_attribute;
        if self.stage == Stage::Resting { self.stage = Stage::Listening; }
    }

    pub fn disconnect(&mut self) {
        self.wants = false;
        if self.connected() { self.outgoing.push_back((3, vec![0x02, 0x13])); } else { self.stage = Stage::Resting; }
    }

    pub fn vanish(&mut self) {
        self.wants = false;
        self.lost_sight();
    }

    pub fn connected(&self) -> bool { matches!(self.stage, Stage::Asking(_) | Stage::Ready) }

    pub fn interval_us(&self) -> u64 { self.current_interval as u64 * 1250 }

    pub fn lost_sight(&mut self) {
        if self.connected() { self.history.push("link gone".into()); }
        self.stage = if self.wants { Stage::Listening } else { Stage::Resting };
        self.scanned = false;
        self.outgoing.clear();
        self.to_keyboard.clear();
        self.in_flight = None;
    }

    fn us(&self, us: u64) -> u64 {
        let true_time = us as i128 * self.hz as i128 / 1_000_000;
        (true_time + true_time * self.clock_error_ppm as i128 / 1_000_000) as u64
    }

    pub fn heard_advertising(&mut self, kind: u16, payload: &[u8], _end: u64) -> AdvertisingReply {
        if self.stage != Stage::Listening || kind & 15 != 0 || payload.len() < 6 { return AdvertisingReply::Nothing; }
        let address: [u8; 6] = payload[..6].try_into().unwrap();
        self.random_address = kind & 0x10 != 0;
        self.keyboard_address = Some(address);
        self.read_name(&payload[6..]);
        if !self.scanned {
            return AdvertisingReply::ScanRequest([&OUR_ADDRESS[..], &address[..]].concat());
        }
        let mut request = [&OUR_ADDRESS[..], &address[..]].concat();
        request.extend(ACCESS_ADDRESS.to_le_bytes());
        request.extend(&CHECKSUM_START.to_le_bytes()[..3]);
        request.push(2);
        request.extend(1u16.to_le_bytes());
        request.extend(self.interval.to_le_bytes());
        request.extend(0u16.to_le_bytes());
        request.extend(((SUPERVISION_US / 10_000) as u16).to_le_bytes());
        request.extend([0xFF, 0xFF, 0xFF, 0xFF, 0x1F, 5 << 5 | HOP]);
        AdvertisingReply::Connect(request)
    }

    pub fn scan_answered(&mut self, payload: &[u8]) {
        if payload.len() >= 6 { self.read_name(&payload[6..]); }
        self.scanned = true;
    }

    fn read_name(&mut self, mut data: &[u8]) {
        while let [length, kind, rest @ ..] = data {
            let n = (*length as usize).saturating_sub(1).min(rest.len());
            if *length == 0 { break; }
            if matches!(kind, 8 | 9) { self.name = String::from_utf8_lossy(&rest[..n]).into_owned(); }
            data = &rest[n..];
        }
    }

    pub fn connecting(&mut self, base: u64) {
        self.stage = Stage::Connecting;
        self.history.push(format!("connecting to {}", self.name));
        self.current_interval = self.interval;
        self.anchor = base + self.us(1250 + 400);
        self.last_heard = base;
        (self.counter, self.silent, self.packets) = (0, 0, 0);
        self.unmapped = HOP as u32;
        (self.sequence, self.expected, self.in_flight, self.update) = (false, false, None, None);
        self.partial.clear();
        self.payload_limit = SHORTEST_PAYLOAD;
        self.agreed_attribute = 23;
        self.outgoing.clear();
        self.outgoing.push_back((3, vec![0x08, 0x20, 0, 0, 0, 0, 0, 0, 0]));
        self.stage = Stage::Asking("mtu");
        let mtu = self.longest_attribute.to_le_bytes();
        self.attribute(&[0x02, mtu[0], mtu[1]]);
    }

    pub fn unanswered(&mut self, _at: u64) { self.lost_sight(); }

    pub fn next_anchor(&self) -> u64 { self.anchor }

    pub fn begin_event(&mut self, at: u64) -> Option<Heard> {
        if !self.connected() { return None; }
        let gone = at.saturating_sub(self.last_heard) > self.us(SUPERVISION_US);
        if gone || self.silent >= ESTABLISHMENT_EVENTS && self.counter == self.silent as u16 {
            self.history.push(if gone { "supervision timeout".into() } else { "never answered".into() });
            self.lost_sight();
            return None;
        }
        self.event_answered = false;
        self.packets = 0;
        Some(Heard { access_address: ACCESS_ADDRESS, checksum_start: CHECKSUM_START, channel: self.unmapped as u8, packet: self.next_packet() })
    }

    fn fill(&mut self) {
        while self.outgoing.len() < 4 && self.stage == Stage::Ready {
            let Some(packet) = self.to_keyboard.pop_front() else { break };
            let handle = self.value.to_le_bytes();
            self.attribute(&[&[0x52, handle[0], handle[1]], &packet[..]].concat());
        }
    }

    fn next_packet(&mut self) -> DataPacket {
        self.packets += 1;
        if self.in_flight.is_none() {
            self.fill();
            self.in_flight = Some(self.outgoing.pop_front().unwrap_or((1, vec![])));
        }
        let (kind, payload) = self.in_flight.clone().unwrap();
        DataPacket { kind, sequence: self.sequence, next_expected: self.expected, more: !self.outgoing.is_empty(), payload }
    }

    pub fn heard_reply(&mut self, packet: Option<DataPacket>, at: u64) -> Option<DataPacket> {
        let packet = packet?;
        self.last_heard = at;
        self.event_answered = true;
        if packet.next_expected != self.sequence {
            self.sequence = !self.sequence;
            let sent = self.in_flight.take();
            if matches!(&sent, Some((3, control)) if control.first() == Some(&0x02)) {
                self.lost_sight();
                return None;
            }
        }
        let more = packet.more;
        if packet.sequence == self.expected {
            self.expected = !self.expected;
            self.take(packet, at);
        }
        if !self.connected() { return None; }
        self.fill();
        let ours = self.in_flight.is_some() || !self.outgoing.is_empty();
        (self.packets < PACKETS_AN_EVENT && (more || ours)).then(|| self.next_packet())
    }

    pub fn end_event(&mut self) {
        if !self.connected() { return; }
        self.silent = if self.event_answered { 0 } else { self.silent + 1 };
        self.anchor += self.us(self.interval_us());
        self.counter = self.counter.wrapping_add(1);
        self.unmapped = (self.unmapped + HOP as u32) % 37;
        if let Some(update) = self.update.filter(|u| u.instant == self.counter) {
            self.current_interval = update.interval;
            self.anchor += self.us(update.offset as u64 * 1250 + 300);
            self.history.push(format!("interval {} us", self.interval_us()));
            self.update = None;
        }
    }

    fn attribute(&mut self, pdu: &[u8]) { self.send(CHANNEL_ATTRIBUTES, pdu); }

    fn send(&mut self, channel: u16, pdu: &[u8]) {
        let mut whole = (pdu.len() as u16).to_le_bytes().to_vec();
        whole.extend(channel.to_le_bytes());
        whole.extend(pdu);
        for (i, part) in whole.chunks(self.payload_limit).enumerate() {
            self.outgoing.push_back((if i == 0 { 2 } else { 1 }, part.to_vec()));
        }
    }

    fn take(&mut self, packet: DataPacket, at: u64) {
        match packet.kind {
            3 => self.control(&packet.payload),
            2 => self.partial = packet.payload,
            1 if !packet.payload.is_empty() => self.partial.extend(packet.payload),
            _ => return,
        }
        if self.partial.len() < 4 { return; }
        let length = u16::from_le_bytes([self.partial[0], self.partial[1]]) as usize;
        if self.partial.len() < 4 + length { return; }
        let whole = std::mem::take(&mut self.partial);
        let pdu = whole[4..4 + length].to_vec();
        match u16::from_le_bytes([whole[2], whole[3]]) {
            CHANNEL_ATTRIBUTES => self.attribute_heard(&pdu, at),
            CHANNEL_SIGNALLING => self.signalling_heard(&pdu),
            CHANNEL_SECURITY if pdu.first() == Some(&0x0B) => {
                self.history.push("security asked for, refused".into());
                self.send(CHANNEL_SECURITY, &[0x05, 0x05]);
            }
            _ => {}
        }
    }

    fn control(&mut self, pdu: &[u8]) {
        let Some(&operation) = pdu.first() else { return };
        match operation {
            0x02 => {
                self.history.push(format!("keyboard ended the link, reason {:02x}", pdu.get(1).unwrap_or(&0)));
                self.lost_sight();
            }
            0x07 | 0x0D | 0x11 => {}
            0x09 => {
                if pdu.get(1).is_some_and(|f| f & 0x20 != 0) {
                    self.outgoing.push_back((3, [&[0x14][..], &length_offer()].concat()));
                }
            }
            0x08 | 0x0E => self.outgoing.push_back((3, vec![0x09, 0x20, 0, 0, 0, 0, 0, 0, 0])),
            0x0C => self.outgoing.push_back((3, vec![0x0C, 0x0B, 0x31, 0x01, 0, 0])),
            0x12 => self.outgoing.push_back((3, vec![0x13])),
            0x14 | 0x15 if pdu.len() >= 9 => {
                self.payload_limit = (pdu[1] as usize).clamp(SHORTEST_PAYLOAD, LONGEST_PAYLOAD);
                if operation == 0x14 { self.outgoing.push_back((3, [&[0x15][..], &length_offer()].concat())); }
            }
            other => self.outgoing.push_back((3, vec![0x07, other])),
        }
    }

    fn signalling_heard(&mut self, pdu: &[u8]) {
        if pdu.len() < 12 || pdu[0] != 0x12 { return; }
        let word = |i: usize| u16::from_le_bytes([pdu[i], pdu[i + 1]]);
        let (shortest, longest) = (word(4), word(6));
        self.send(CHANNEL_SIGNALLING, &[0x13, pdu[1], 2, 0, 0, 0]);
        let wanted = self.interval.clamp(shortest, longest.max(shortest));
        self.history.push(format!("keyboard asks for an interval of {shortest} to {longest}"));
        if wanted != self.current_interval && self.update.is_none() { self.change_interval(wanted); }
    }

    pub fn change_interval(&mut self, interval: u16) {
        let instant = self.counter.wrapping_add(UPDATE_AFTER_EVENTS);
        let offset = 2u16;
        let mut pdu = vec![0x00, 1];
        for word in [offset, interval, 0, (SUPERVISION_US / 10_000) as u16, instant] { pdu.extend(word.to_le_bytes()); }
        self.outgoing.push_front((3, pdu));
        self.update = Some(Update { instant, interval, offset });
    }

    fn attribute_heard(&mut self, pdu: &[u8], at: u64) {
        let Some(&operation) = pdu.first() else { return };
        let word = |i: usize| pdu.get(i..i + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
        match operation {
            0x1B => {
                if word(1) == self.value { self.from_keyboard.push_back((at, pdu[3..].to_vec())); }
                return;
            }
            0x02 => {
                let ours = self.longest_attribute.to_le_bytes();
                return self.attribute(&[0x03, ours[0], ours[1]]);
            }
            0x04 | 0x06 | 0x08 | 0x0A | 0x0C | 0x10 | 0x12 => {
                return self.attribute(&[0x01, operation, pdu.get(1).copied().unwrap_or(0), pdu.get(2).copied().unwrap_or(0), 0x06]);
            }
            _ => {}
        }
        match (self.stage.clone(), operation) {
            (Stage::Asking("mtu"), 0x03 | 0x01) => {
                if operation == 0x03 { self.agreed_attribute = word(1).min(self.longest_attribute).max(23); }
                self.stage = Stage::Asking("service");
                let mut ask = vec![0x06, 1, 0, 0xFF, 0xFF, 0x00, 0x28];
                ask.extend(MIDI_SERVICE.to_le_bytes());
                self.attribute(&ask);
            }
            (Stage::Asking("service"), 0x07) => {
                self.service = (word(1), word(3));
                self.stage = Stage::Asking("characteristic");
                let (a, b) = (self.service.0.to_le_bytes(), self.service.1.to_le_bytes());
                self.attribute(&[0x08, a[0], a[1], b[0], b[1], 0x03, 0x28]);
            }
            (Stage::Asking("characteristic"), 0x09) => {
                let size = pdu[1] as usize;
                let found = pdu[2..].chunks(size.max(1)).find(|c| c.len() == 21 && c[5..21] == MIDI_CHARACTERISTIC.to_le_bytes());
                let Some(found) = found else { return self.give_up("no MIDI characteristic") };
                self.value = u16::from_le_bytes([found[3], found[4]]);
                self.stage = Stage::Asking("notify");
                let (a, b) = ((self.value + 1).to_le_bytes(), self.service.1.to_le_bytes());
                self.attribute(&[0x04, a[0], a[1], b[0], b[1]]);
            }
            (Stage::Asking("notify"), 0x05) => {
                let found = pdu[2..].chunks(4).find(|c| c.len() == 4 && c[2..] == [0x02, 0x29]);
                let Some(found) = found else { return self.give_up("no notifications") };
                self.notify = u16::from_le_bytes([found[0], found[1]]);
                self.stage = Stage::Asking("read");
                let h = self.value.to_le_bytes();
                self.attribute(&[0x0A, h[0], h[1]]);
            }
            (Stage::Asking("read"), 0x0B | 0x01) => {
                self.stage = Stage::Asking("subscribe");
                let h = self.notify.to_le_bytes();
                self.attribute(&[0x12, h[0], h[1], 1, 0]);
            }
            (Stage::Asking("subscribe"), 0x13) => {
                self.stage = Stage::Ready;
                self.history.push(format!("ready, {} byte attributes, every {} us", self.agreed_attribute, self.interval_us()));
            }
            (Stage::Asking(what), 0x01) => self.give_up(what),
            _ => {}
        }
    }

    fn give_up(&mut self, why: &str) {
        self.history.push(format!("gave up: {why}"));
        self.outgoing.push_back((3, vec![0x02, 0x13]));
    }
}

fn length_offer() -> [u8; 8] {
    let longest = (LONGEST_PAYLOAD as u16).to_le_bytes();
    let time = 2120u16.to_le_bytes();
    [longest[0], longest[1], time[0], time[1], longest[0], longest[1], time[0], time[1]]
}
