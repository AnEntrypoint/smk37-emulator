use crate::central::{AdvertisingReply, Central, DataPacket};
use crate::Soc;
use fm1_core::Bus;

pub const LINKS: usize = 8;
pub const IRQ_RECEIVED: u8 = 29;
pub const IRQ_EVENT: u8 = 45;
pub const INTER_FRAME_US: u64 = 150;

const COLUMNS: usize = 17;
const SLOT_US: u64 = 625;
const LONGEST_STALL_US: u64 = 150_000;
const TRANSMIT_WINDOW_DELAY_US: u64 = 1250;
const ADVERTISING_ADDRESS: u32 = 0x8E89_BED6;
const CONTROL_BLOCK_ENABLED: u16 = 0x8000;

const FIELD_ADVERTISING: u32 = 0x004;
const FIELD_ACCESS_ADDRESS: u32 = 0x00A;
const FIELD_TRANSMIT_TOGGLE: u32 = 0x00E;
const FIELD_RECEIVE_TOGGLE: u32 = 0x010;
const FIELD_TRANSMIT_POINTER: u32 = 0x012;
const FIELD_ADVERTISING_HEADER: u32 = 0x016;
const FIELD_DATA_HEADER: u32 = 0x01A;
const FIELD_RECEIVE_POINTER: u32 = 0x01E;
const FIELD_WINDOW: u32 = 0x022;
const FIELD_RECEIVED_HEADERS: u32 = 0x026;
const FIELD_CHANNEL_MAP: u32 = 0x02E;
const FIELD_LAST_CHANNEL: u32 = 0x034;
const FIELD_LONGEST_RECEIVED: u32 = 0x036;
const FIELD_RECEIVE_STATUS: u32 = 0x038;
const FIELD_CHECKSUM_START: u32 = 0x044;
const FIELD_WIDENING: u32 = 0x048;
const FIELD_LOCAL_ADDRESS: u32 = 0x052;
const FIELD_EVENT_COUNTER: u32 = 0x058;
const FIELD_INTERFRAME: u32 = 0x062;
const FIELD_TRANSMIT_CONTROL: u32 = 0x064;
const FIELD_RECEIVE_CONTROL: u32 = 0x066;
const FIELD_USED_CHANNELS: u32 = 0x090;

const STATUS_GOOD: u16 = 0x9001;
const STATUS_ACKNOWLEDGED: u16 = 0x0100;

pub fn airtime_us(payload: usize) -> u64 {
    (1 + 4 + 2 + payload as u64 + 3) * 8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State { Idle, Scanning, Advertising, Initiating, Master, Peripheral }

fn state_of(column: u16) -> State {
    match column >> 12 & 7 {
        1 => State::Scanning,
        2 => State::Advertising,
        3 => State::Initiating,
        6 => State::Master,
        7 => State::Peripheral,
        _ => State::Idle,
    }
}

#[derive(Clone, Debug)]
enum Step {
    Advertise { index: u32, event_start: u64 },
    AdvertisingReceived { header: [u8; 2], payload: Vec<u8> },
    ScanAnswered { payload: Vec<u8> },
    ConnectionBegins { base: u64 },
    Anchor,
    CentralSent { packet: DataPacket },
    Reply,
    Replied { packet: DataPacket },
    WindowEnds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InFlight { Nothing, Empty, Data }

#[derive(Clone)]
struct Link {
    columns: [u16; COLUMNS],
    generation: u32,
    steps: Vec<(u64, u32, Step)>,
    base: u64,
    heard_at: Option<u64>,
    missed: u32,
    offset_waits: bool,
    counter: u16,
    unmapped: u32,
    sequence: bool,
    expected: bool,
    in_flight: InFlight,
    busy_until: u64,
}

impl Default for Link {
    fn default() -> Self {
        Link {
            columns: [0; COLUMNS], generation: 0, steps: vec![], base: 0, heard_at: None, missed: 0, offset_waits: false,
            counter: 0, unmapped: 0, sequence: false, expected: false, in_flight: InFlight::Nothing, busy_until: 0,
        }
    }
}

impl Link {
    fn state(&self) -> State { state_of(self.columns[2]) }
    fn interval_slots(&self) -> u64 { self.columns[1] as u64 | (self.columns[15] as u64 & 0x7FFF) << 16 }
    fn at(&mut self, when: u64, step: Step) { self.steps.push((when, self.generation, step)); }
    fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.steps.clear();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub advertised: u64,
    pub scans_answered: u64,
    pub connections: u64,
    pub events: u64,
    pub events_missed: u64,
    pub packets_lost: u64,
    pub receive_buffers_full: u64,
}

pub struct Radio {
    pub on: bool,
    pub central: Central,
    pub counts: Counts,
    hz: u64,
    now: u64,
    words: std::collections::BTreeMap<u32, u32>,
    links: Vec<Link>,
    column_result: u32,
    enables: u32,
    pending: u32,
    second_enables: u32,
    baseband_registers: [u8; 256],
    baseband_answer: u32,
    dice: u64,
    stalled_until: u64,
    central_link: usize,
}

impl Default for Radio {
    fn default() -> Self {
        Radio {
            on: false, central: Central::default(), counts: Counts::default(), hz: 0, now: 0, words: Default::default(),
            links: vec![Link::default(); LINKS], column_result: 0, enables: 0, pending: 0, second_enables: 0,
            baseband_registers: [0; 256], baseband_answer: 0, dice: 0x9E37_79B9_7F4A_7C15, stalled_until: 0,
            central_link: 0,
        }
    }
}

struct Block<'a> { soc: &'a mut Soc, base: u32, at: u32 }

impl Block<'_> {
    fn get(&mut self, field: u32) -> u16 { self.soc.read16(self.at + field) }
    fn set(&mut self, field: u32, value: u16) { let at = self.at + field; self.soc.not_by_a_core(|s| s.write16(at, value)) }
    fn byte(&mut self, field: u32) -> u8 { self.soc.read8(self.at + field) }
    fn set_byte(&mut self, field: u32, value: u8) { let at = self.at + field; self.soc.not_by_a_core(|s| s.write8(at, value)) }
    fn transmit_payload(&mut self, buffer: u32, length: usize) -> Vec<u8> {
        let from = self.base + self.get(FIELD_TRANSMIT_POINTER + 2 * buffer) as u32;
        (0..length as u32).map(|i| self.soc.read8(from + i)).collect()
    }
    fn store_received(&mut self, buffer: u32, headers: [u16; 2], payload: &[u8], status: u16) {
        let to = self.base + self.get(FIELD_RECEIVE_POINTER + 2 * buffer) as u32;
        for (i, &b) in payload.iter().enumerate() { self.soc.not_by_a_core(|s| s.write8(to + i as u32, b)); }
        self.set(FIELD_RECEIVED_HEADERS + 2 * buffer, headers[0]);
        self.set(FIELD_RECEIVED_HEADERS + 4 + 2 * buffer, headers[1]);
        self.set(FIELD_RECEIVE_STATUS + 2 * buffer, status);
        let toggle = self.get(FIELD_RECEIVE_TOGGLE);
        self.set(FIELD_RECEIVE_TOGGLE, toggle ^ 1);
    }
}

impl Radio {
    pub fn switch_on(&mut self, hz: u64, now: u64) {
        self.on = true;
        self.hz = hz;
        self.now = now;
        self.central.set_clock(hz);
    }

    pub fn chip_reset(&mut self) {
        let old = std::mem::take(self);
        *self = Radio { on: old.on, hz: old.hz, now: old.now, counts: old.counts, central: old.central, dice: old.dice, ..Radio::default() };
        self.central.lost_sight();
    }

    fn us(&self, us: u64) -> u64 { (us as u128 * self.hz as u128 / 1_000_000) as u64 }

    fn throw(&mut self) -> u64 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 7;
        self.dice ^= self.dice << 17;
        self.dice
    }

    fn lost_on_the_way(&mut self) -> bool {
        let share = |dice: u64| (dice >> 11) as f64 / (1u64 << 53) as f64;
        if self.central.stalls > 0.0 && self.now >= self.stalled_until && share(self.throw()) <= self.central.stalls {
            let long = self.throw() % LONGEST_STALL_US;
            self.stalled_until = self.now + self.us(long);
        }
        let lost = self.now < self.stalled_until || share(self.throw()) <= self.central.loss && self.central.loss > 0.0;
        self.counts.packets_lost += lost as u64;
        lost
    }

    pub fn next(&self) -> u64 {
        if !self.on { return u64::MAX; }
        self.links.iter().flat_map(|l| l.steps.iter().map(|s| s.0)).min().unwrap_or(u64::MAX)
    }

    pub fn irq_lines(&self) -> (bool, bool) {
        let served = self.enables & self.pending;
        (served & 0xFF00 != 0, served & 0xFF != 0)
    }

    pub fn read(&self, addr: u32, now: u64) -> u32 {
        match addr {
            0x28024 => self.column_result,
            0x28028 => self.enables,
            0x28030 => self.pending,
            0x28038 => if self.links.iter().any(|l| now < l.busy_until) { 2 } else { 0 },
            0x2804C => self.second_enables & 0xFF,
            0x28050 => 0,
            0x20000..=0x203FF => 0,
            _ => self.words.get(&addr).copied().unwrap_or(0),
        }
    }

    pub fn write(&mut self, addr: u32, value: u32, now: u64) {
        self.now = now;
        match addr {
            0x2801C => self.column_command(value),
            0x28028 => self.enables = value,
            0x2802C => self.pending &= !value,
            0x2804C => self.second_enables = value & 0xFF,
            _ => { self.words.insert(addr, value); }
        }
    }

    pub fn baseband_port_read(&self) -> u32 { self.baseband_answer }

    pub fn baseband_port_write(&mut self, value: u32) {
        let register = (value >> 8 & 0xFF) as usize;
        if value & 1 << 16 != 0 {
            self.baseband_answer = value & 0xFF00 | self.baseband_registers[register] as u32;
        } else {
            self.baseband_registers[register] = value as u8;
            self.baseband_answer = value & 0xFFFF;
        }
    }

    fn column_command(&mut self, command: u32) {
        let (column, link, operation) = ((command >> 10) as usize, (command >> 4 & 7) as usize, command & 15);
        if column >= COLUMNS { return; }
        if operation == 2 {
            self.column_result = self.links[link].columns[column] as u32;
            return;
        }
        if operation != 5 { return; }
        let value = self.words.get(&0x28020).copied().unwrap_or(0) as u16;
        let now = self.now;
        if column == 14 && link == self.central_link && self.central.connected() { self.central.lost_sight(); }
        let l = &mut self.links[link];
        let was = l.state();
        l.columns[column] = value;
        match column {
            4 => l.offset_waits = value & 0x8000 != 0,
            6 if was == State::Peripheral => l.unmapped = value as u32 & 0x1F,
            14 if value & 0x8000 != 0 => {
                l.stop();
                let start = now + self.hz * SLOT_US / 1_000_000;
                match state_of(self.links[link].columns[2]) {
                    State::Advertising => self.links[link].at(start, Step::Advertise { index: 0, event_start: start }),
                    State::Scanning | State::Initiating => self.links[link].at(start, Step::WindowEnds),
                    _ => {}
                }
            }
            14 => l.stop(),
            _ => {}
        }
        if column == 2 && was != State::Peripheral && self.links[link].state() == State::Peripheral {
            let l = &mut self.links[link];
            (l.counter, l.missed, l.sequence, l.expected, l.in_flight) = (0, 0, false, false, InFlight::Nothing);
            self.counts.connections += 1;
        }
    }

    fn block<'a>(&self, soc: &'a mut Soc, link: usize) -> Option<Block<'a>> {
        let base = self.words.get(&0x2FC84).copied().unwrap_or(0);
        if base == 0 { return None; }
        let entry = soc.read16(base + 2 * link as u32);
        (entry & CONTROL_BLOCK_ENABLED != 0).then(|| Block { soc, base, at: base + (entry & 0x7FFF) as u32 })
    }

    pub fn run(&mut self, soc: &mut Soc) {
        self.now = soc.periph.cycles;
        for link in 0..LINKS {
            loop {
                let due = self.links[link].steps.iter().enumerate().filter(|(_, s)| s.0 <= self.now).min_by_key(|(_, s)| s.0).map(|(i, _)| i);
                let Some(i) = due else { break };
                let (at, generation, step) = self.links[link].steps.swap_remove(i);
                if generation == self.links[link].generation { self.step(soc, link, at, step); }
            }
        }
    }

    fn raise(&mut self, bit: u32) { self.pending |= bit; }

    fn step(&mut self, soc: &mut Soc, link: usize, at: u64, step: Step) {
        match step {
            Step::Advertise { index, event_start } => self.advertise(soc, link, at, index, event_start),
            Step::AdvertisingReceived { header, payload } => self.advertising_received(soc, link, header, &payload),
            Step::ScanAnswered { payload } => {
                self.counts.scans_answered += 1;
                self.central.scan_answered(&payload);
            }
            Step::ConnectionBegins { base } => {
                if self.links[link].state() != State::Peripheral { return self.central.unanswered(at); }
                self.links[link].base = base;
                let anchor = self.central.next_anchor();
                self.links[link].at(anchor.max(at), Step::Anchor);
            }
            Step::Anchor => self.anchor(soc, link, at),
            Step::CentralSent { packet } => self.central_sent(soc, link, at, packet),
            Step::Reply => self.reply(soc, link, at),
            Step::Replied { packet } => self.replied(soc, link, at, packet),
            Step::WindowEnds => {
                self.raise(1 << link);
                let next = at + self.us(self.links[link].interval_slots().max(1) * SLOT_US);
                self.links[link].busy_until = next;
                self.links[link].at(next, Step::WindowEnds);
            }
        }
    }

    fn advertise(&mut self, soc: &mut Soc, link: usize, at: u64, index: u32, event_start: u64) {
        let Some(mut block) = self.block(soc, link) else { return };
        let spacing = block.get(FIELD_ADVERTISING);
        let length = (block.get(FIELD_DATA_HEADER) >> 8) as usize;
        let kind = block.get(FIELD_ADVERTISING_HEADER);
        let payload = block.transmit_payload(0, length);
        let end = at + self.us(airtime_us(length));
        self.links[link].busy_until = end;
        self.counts.advertised += 1;
        let heard = !self.lost_on_the_way();
        let reply = if heard { self.central.heard_advertising(kind, &payload, end) } else { AdvertisingReply::Nothing };
        let gap = self.us(INTER_FRAME_US);
        let receiver = if kind & 0x10 != 0 { 0x80 } else { 0 };
        match reply {
            AdvertisingReply::Nothing => {}
            AdvertisingReply::ScanRequest(request) => {
                let received = end + gap + self.us(airtime_us(request.len()));
                let mut block = self.block(soc, link).unwrap();
                let answer_length = (block.get(FIELD_DATA_HEADER + 2) >> 8) as usize;
                let answer = block.transmit_payload(1, answer_length);
                self.links[link].at(received, Step::AdvertisingReceived { header: [0x43 | receiver, request.len() as u8], payload: request });
                let answered = received + gap + self.us(airtime_us(answer_length));
                self.links[link].at(answered, Step::ScanAnswered { payload: answer });
            }
            AdvertisingReply::Connect(request) => {
                let received = end + gap + self.us(airtime_us(request.len()));
                self.central_link = link;
                self.central.connecting(received + self.us(TRANSMIT_WINDOW_DELAY_US));
                self.links[link].at(received, Step::AdvertisingReceived { header: [0x45 | receiver, request.len() as u8], payload: request });
                let base = received + self.us(TRANSMIT_WINDOW_DELAY_US);
                self.links[link].at(base, Step::ConnectionBegins { base });
                return;
            }
        }
        let packets = (spacing >> 14).max(1) as u32;
        if index + 1 < packets {
            let next = at + self.us((spacing & 0x3FFF) as u64);
            self.links[link].at(next, Step::Advertise { index: index + 1, event_start });
        } else {
            self.raise(1 << link);
            let columns = self.links[link].columns;
            let delay = if columns[8] & 0x8000 != 0 { self.throw() % 10_000 } else { 0 };
            let next = event_start + self.us(self.links[link].interval_slots().max(32) * SLOT_US + delay);
            self.links[link].at(next, Step::Advertise { index: 0, event_start: next });
        }
    }

    fn advertising_received(&mut self, soc: &mut Soc, link: usize, header: [u8; 2], payload: &[u8]) {
        let Some(mut block) = self.block(soc, link) else { return };
        let ours: Vec<u8> = (0..3).flat_map(|i| block.get(FIELD_LOCAL_ADDRESS + 2 * i).to_le_bytes()).collect();
        if payload.get(6..12) != Some(&ours[..]) { return; }
        let buffer = block.get(FIELD_RECEIVE_TOGGLE) as u32 & 1;
        block.store_received(buffer, [u16::from_le_bytes(header), (header[1] as u16) << 8], payload, STATUS_GOOD);
        self.raise(0x100 << link);
    }

    fn window(&mut self, soc: &mut Soc, link: usize) -> Option<(u64, u64)> {
        let mut block = self.block(soc, link)?;
        let widening = block.get(FIELD_WIDENING) as u64 * SLOT_US + (block.get(FIELD_WIDENING + 2) & 0xFFF) as u64;
        let length = block.get(FIELD_WINDOW) as u64 | (block.get(FIELD_WINDOW + 2) as u64) << 16;
        let l = &mut self.links[link];
        let offset = if std::mem::take(&mut l.offset_waits) { (l.columns[4] & 0x7FFF) as u64 * SLOT_US } else { 0 };
        let widened = widening * (l.missed as u64 + 1);
        l.base += (offset as u128 * self.hz as u128 / 1_000_000) as u64;
        let base = self.links[link].base;
        Some((base.saturating_sub(self.us(widened)), base + self.us(length.max(50) + widened)))
    }

    fn channel(&mut self, soc: &mut Soc, link: usize) -> Option<u8> {
        let unmapped = self.links[link].unmapped;
        let mut block = self.block(soc, link)?;
        let map = [block.get(FIELD_CHANNEL_MAP), block.get(FIELD_CHANNEL_MAP + 2), block.get(FIELD_CHANNEL_MAP + 4)];
        if map[(unmapped >> 4) as usize] >> (unmapped & 15) & 1 != 0 { return Some(unmapped as u8); }
        let used = (map[2] >> 5) as u32;
        (used > 0).then(|| block.byte(FIELD_USED_CHANNELS + unmapped % used))
    }

    fn anchor(&mut self, soc: &mut Soc, link: usize, at: u64) {
        if self.links[link].state() != State::Peripheral { return self.central.unanswered(at); }
        let Some(heard) = self.central.begin_event(at) else {
            self.links[link].stop();
            return self.keep_missing(link, at);
        };
        let window = self.window(soc, link);
        let channel = self.channel(soc, link);
        let agreed = self.block(soc, link).is_some_and(|mut b| {
            let address = b.get(FIELD_ACCESS_ADDRESS) as u32 | (b.get(FIELD_ACCESS_ADDRESS + 2) as u32) << 16;
            let checksum = b.get(FIELD_CHECKSUM_START) as u32 | (b.get(FIELD_CHECKSUM_START + 2) as u32 & 0xFF) << 16;
            address != ADVERTISING_ADDRESS && address == heard.access_address && checksum == heard.checksum_start
        });
        let in_window = window.is_some_and(|(from, to)| (from..=to).contains(&at));
        if !agreed || !in_window || channel != Some(heard.channel) || self.lost_on_the_way() {
            self.counts.events_missed += 1;
            if std::env::var_os("SMK37_RADIO_TRACE").is_some() {
                eprintln!("radio: event {} missed: agreed {agreed} at {at} window {window:?} channel {channel:?} of {}", self.links[link].counter, heard.channel);
            }
            self.links[link].missed += 1;
            return self.end_event(link, at + self.us(50));
        }
        let l = &mut self.links[link];
        l.heard_at = Some(at);
        l.missed = 0;
        let received = at + self.us(airtime_us(heard.packet.payload.len()));
        self.links[link].busy_until = received + self.us(INTER_FRAME_US + airtime_us(255));
        self.links[link].at(received, Step::CentralSent { packet: heard.packet });
    }

    fn keep_missing(&mut self, link: usize, at: u64) {
        self.links[link].missed += 1;
        self.counts.events_missed += 1;
        self.end_event(link, at + self.us(50));
    }

    fn central_sent(&mut self, soc: &mut Soc, link: usize, at: u64, packet: DataPacket) {
        let channel = self.channel(soc, link).unwrap_or(0);
        let l = &self.links[link];
        let (sequence, expected, in_flight, counter) = (l.sequence, l.expected, l.in_flight, l.counter);
        let Some(mut block) = self.block(soc, link) else { return };
        let acknowledged = in_flight != InFlight::Nothing && packet.next_expected != sequence;
        if acknowledged {
            let toggle = block.get(FIELD_TRANSMIT_TOGGLE);
            let field = FIELD_TRANSMIT_CONTROL + (toggle as u32 & 1);
            let control = block.byte(field);
            block.set_byte(field, control | 1);
            block.set(FIELD_TRANSMIT_TOGGLE, toggle ^ 1);
        }
        let buffer = block.get(FIELD_RECEIVE_TOGGLE) as u32 & 1;
        let free = block.byte(FIELD_RECEIVE_CONTROL + buffer) & 1 == 0;
        let fits = packet.payload.len() <= block.get(FIELD_LONGEST_RECEIVED) as usize;
        if free && fits {
            let status = STATUS_GOOD | if acknowledged { STATUS_ACKNOWLEDGED } else { 0 };
            block.set(FIELD_EVENT_COUNTER, counter);
            block.set(FIELD_LAST_CHANNEL, channel as u16);
            block.store_received(buffer, [packet.header_byte() as u16, packet.header_byte() as u16 | (packet.payload.len() as u16) << 8], &packet.payload, status);
            let field = FIELD_RECEIVE_CONTROL + buffer;
            let control = block.byte(field);
            block.set_byte(field, control | 1);
            self.raise(0x100 << link);
        } else {
            self.counts.receive_buffers_full += 1;
        }
        let l = &mut self.links[link];
        if acknowledged {
            l.sequence = !l.sequence;
            l.in_flight = InFlight::Nothing;
        }
        if free && fits && packet.sequence == expected { l.expected = !expected; }
        let reply = at + self.us(INTER_FRAME_US);
        self.links[link].at(reply, Step::Reply);
    }

    fn reply(&mut self, soc: &mut Soc, link: usize, at: u64) {
        let (sequence, expected, was) = (self.links[link].sequence, self.links[link].expected, self.links[link].in_flight);
        let Some(mut block) = self.block(soc, link) else { return };
        let buffer = block.get(FIELD_TRANSMIT_TOGGLE) as u32 & 1;
        let field = FIELD_TRANSMIT_CONTROL + buffer;
        let control = block.byte(field);
        let now = match was {
            InFlight::Nothing if control & 1 != 0 => {
                block.set_byte(field, control & !1);
                InFlight::Empty
            }
            InFlight::Nothing => InFlight::Data,
            same => same,
        };
        let more_waiting = block.get(FIELD_INTERFRAME) & 0x40 != 0;
        let (kind, more, payload) = if now == InFlight::Data {
            let header = block.get(FIELD_DATA_HEADER + 2 * buffer);
            let payload = block.transmit_payload(buffer, (header >> 8) as usize);
            ((header & 3) as u8, header & 8 != 0, payload)
        } else {
            let other = block.byte(FIELD_TRANSMIT_CONTROL + (buffer ^ 1)) & 1 == 0;
            (1, more_waiting || other, vec![])
        };
        self.links[link].in_flight = now;
        let packet = DataPacket { kind, sequence, next_expected: expected, more, payload };
        let sent = at + self.us(airtime_us(packet.payload.len()));
        self.links[link].at(sent, Step::Replied { packet });
    }

    fn replied(&mut self, _soc: &mut Soc, link: usize, at: u64, packet: DataPacket) {
        let more = packet.more;
        let lost = self.lost_on_the_way();
        let next = self.central.heard_reply(if lost { None } else { Some(packet) }, at);
        match next {
            Some(packet) if !lost && !self.lost_on_the_way() => {
                let received = at + self.us(INTER_FRAME_US + airtime_us(packet.payload.len()));
                self.links[link].busy_until = received + self.us(INTER_FRAME_US + airtime_us(255));
                self.links[link].at(received, Step::CentralSent { packet });
            }
            _ => {
                let _ = more;
                self.end_event(link, at)
            }
        }
    }

    fn end_event(&mut self, link: usize, at: u64) {
        self.central.end_event();
        let interval = self.us(self.links[link].interval_slots() * SLOT_US);
        let l = &mut self.links[link];
        l.base = l.heard_at.take().unwrap_or(l.base) + interval;
        l.counter = l.counter.wrapping_add(1);
        l.columns[3] = l.counter;
        l.unmapped = (l.unmapped + (l.columns[6] as u32 >> 8 & 0x1F)) % 37;
        l.busy_until = at;
        let own = l.base;
        self.counts.events += 1;
        self.raise(1 << link);
        let next = if self.central.connected() { self.central.next_anchor() } else { own };
        self.links[link].at(next.max(at + 1), Step::Anchor);
    }
}
