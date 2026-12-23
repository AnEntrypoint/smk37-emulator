use super::*;
use crate::machine::Options;
use crate::{Periph, XIP_BASE};
use fm1_core::Bus;

const DATA: u32 = RAM_BASE + 0x2000;
const STACK: u32 = RAM_BASE + 0x8000;
const HANDLER: u32 = 0x4000;
const SECOND_CORE: u32 = 0x5000;
const SECOND_CORE_ENTRY: u32 = 0x01C7_FFF8;
const RELEASE: u32 = 0x10008;
const REST: [u8; 2] = [0xf7, 0x9f];
const NOTHING: [u8; 2] = [0x20, 0x00];
const INTERRUPTS_OFF: [u8; 2] = [0x60, 0x00];
const INTERRUPTS_ON: [u8; 2] = [0x61, 0x00];
const LOCK: [u8; 2] = [0x41, 0x00];
const UNLOCK: [u8; 2] = [0x40, 0x00];
const RETURN: [u8; 2] = [0x80, 0x00];
const RETURN_FROM_INTERRUPT: [u8; 2] = [0x81, 0x00];
const PUSH: [u8; 2] = [0x10, 0x04];
const STORE_R3_AT_R4_AND_STEP: [u8; 2] = [0xc3, 0x05];

fn set(r: u8, v: u32) -> Vec<u8> { [&[0xc0 | r, 0xff][..], &v.to_le_bytes()].concat() }
fn store(at: u8, from: u8) -> Vec<u8> { (0x6080u16 | from as u16 | (at as u16) << 4).to_le_bytes().to_vec() }
fn load(to: u8, at: u8) -> Vec<u8> { (0x6000u16 | to as u16 | (at as u16) << 4).to_le_bytes().to_vec() }
fn count(r: u8) -> Vec<u8> { (0x21c0u16 | r as u16).to_le_bytes().to_vec() }
fn goto(r: u8) -> Vec<u8> { vec![0xd0 | r, 0x00] }
fn call(r: u8) -> Vec<u8> { vec![0xc0 | r, 0x00] }
fn store_indexed(base: u8, index: u8, from: u8) -> Vec<u8> { vec![0xd8, 0xec, base << 4 | 3, from << 4 | index] }
fn skip_if_bit_5_of_r2() -> Vec<u8> { vec![0x61, 0xff, 0x20, 0x20, 0x01, 0x00] }
fn skip_if_r1_is_r2() -> Vec<u8> { vec![0x01, 0xe8, 0x02, 0x20] }

fn forever(body: &[u8]) -> Vec<u8> {
    let back = (-(body.len() as i32 + 6) / 2) as i16;
    [body, &[0x60, 0xff, 0x00, 0x20], &back.to_le_bytes()].concat()
}

fn program(parts: &[(u32, Vec<u8>)]) -> Machine {
    let mut image = NOTHING.repeat(0x4000);
    for (at, code) in parts { image[*at as usize..*at as usize + code.len()].copy_from_slice(code); }
    let mut m = Machine::from_image(image, XIP_BASE, &Options::default());
    m.cpu.sp = STACK;
    m
}

fn simple(code: &[Vec<u8>]) -> Machine { program(&[(0, [code.concat(), REST.to_vec()].concat())]) }

fn data(name: &str, address: u32, size: u32) -> Symbol { Symbol { name: name.into(), address, size, is_code: false } }
fn code(name: &str, address: u32, size: u32) -> Symbol { Symbol { name: name.into(), address, size, is_code: true } }

fn found(m: &Machine) -> Vec<Kind> {
    let mut kinds: Vec<Kind> = m.findings().iter().map(|f| f.kind).collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

fn look(mut m: Machine, checks: Checks, n: u32) -> (Vec<Kind>, Machine) {
    m.check(Checks { stop: false, ..checks });
    m.run(n).unwrap();
    (found(&m), m)
}

fn kinds_of(code: &[Vec<u8>], checks: Checks) -> Vec<Kind> { look(simple(code), checks, 60).0 }

#[test]
fn an_address_from_memory_never_written_is_found_and_a_written_one_is_not() {
    let use_it = [set(0, DATA), load(1, 0), load(2, 1)];
    assert!(kinds_of(&use_it, Checks::default()).contains(&Kind::UndefinedAddress));
    let written = [set(0, DATA), set(1, DATA + 16), store(0, 1), store(1, 1), load(1, 0), load(2, 1)];
    assert_eq!(kinds_of(&written, Checks::default()), []);
}

#[test]
fn copying_memory_never_written_is_no_finding_but_deciding_on_the_copy_is() {
    let copy = [set(0, DATA), set(3, DATA + 64), load(2, 0), store(3, 2), load(2, 3)];
    assert_eq!(kinds_of(&copy, Checks::default()), []);
    let (kinds, m) = look(simple(&[copy.concat(), skip_if_bit_5_of_r2()]), Checks::default(), 60);
    assert_eq!((kinds, m.findings()[0].address), (vec![Kind::UndefinedBranch], DATA + 64));
}

#[test]
fn a_magic_word_looked_for_in_fresh_memory_is_told_apart() {
    let test = [set(0, DATA), set(2, 0x1234_5678), load(1, 0), skip_if_r1_is_r2()];
    assert_eq!(kinds_of(&test, Checks::default()), [Kind::UndefinedMatch]);
    let loaded = Checks { loaded: vec![DATA..DATA + 4], ..Checks::default() };
    assert_eq!(kinds_of(&test, loaded), []);
}

#[test]
fn an_undefined_value_given_to_a_peripheral_is_found() {
    let give = [set(0, DATA), set(3, 0x10908), load(1, 0), store(3, 1)];
    assert_eq!(kinds_of(&give, Checks::default()), [Kind::UndefinedToPeripheral]);
}

#[test]
fn null_pointers_missing_memory_and_the_flash_window_stop_a_store() {
    let at = |address| kinds_of(&[set(0, address), set(1, 5), store(0, 1)], Checks::default());
    assert_eq!(at(0x10), [Kind::NullPage]);
    assert_eq!(at(0x5000_0000), [Kind::Unmapped]);
    assert_eq!(at(XIP_BASE + 0x3000), [Kind::WroteFlashWindow]);
    assert_eq!(at(DATA), []);
}

#[test]
fn a_word_at_an_odd_address_is_found() {
    let at = |address| kinds_of(&[set(0, address), set(1, 5), store(0, 1)], Checks::default());
    assert_eq!(at(DATA + 2), [Kind::Misaligned]);
    assert_eq!(at(DATA + 4), []);
}

#[test]
fn a_loop_that_steps_over_the_neighbour_is_found() {
    let neighbours = || Checks { symbols: vec![data("table", DATA, 16), data("neighbour", DATA + 16, 64)], ..Checks::default() };
    let fill = forever(&STORE_R3_AT_R4_AND_STEP);
    let used = [set(4, DATA + 16), set(3, 1), store(4, 3), set(4, DATA), fill.clone()];
    let (kinds, m) = look(simple(&used), neighbours(), 16);
    assert_eq!(kinds, [Kind::WroteOutside]);
    assert_eq!(m.findings()[0].address, DATA + 16);
    assert!(m.findings()[0].text.contains("neighbour"));
    let clearing_both_at_start = [set(3, 1), set(4, DATA), fill];
    assert_eq!(look(simple(&clearing_both_at_start), neighbours(), 16).0, []);
}

#[test]
fn an_index_past_the_end_is_found() {
    let with = |index| {
        let symbols = vec![data("table", DATA, 16), data("neighbour", DATA + 16, 16)];
        kinds_of(&[set(0, DATA), set(1, index), store_indexed(0, 1, 1)], Checks { symbols, ..Checks::default() })
    };
    assert_eq!(with(20), [Kind::IndexedOutside]);
    assert_eq!(with(12), []);
}

#[test]
fn running_into_data_is_found() {
    let run = |symbol| {
        let mut m = simple(&[set(0, DATA), goto(0)]);
        m.soc.ram.load(DATA - RAM_BASE, &[NOTHING.repeat(16), REST.to_vec()].concat());
        look(m, Checks { symbols: vec![symbol], ..Checks::default() }, 40).0
    };
    assert_eq!(run(data("table", DATA, 64)), [Kind::ExecutedData]);
    assert_eq!(run(code("routine", DATA, 64)), []);
    assert_eq!(kinds_of(&[set(0, DATA), goto(0)], Checks { undefined: true, ..Checks::default() })[0], Kind::ExecutedData);
}

#[test]
fn writing_over_code_that_ran_is_found() {
    let run = |called_first: bool| {
        let first = if called_first { call(0) } else { NOTHING.to_vec() };
        let mut m = simple(&[set(0, DATA), set(1, 0x0080_0080), first, store(0, 1), call(0)]);
        m.soc.ram.load(DATA - RAM_BASE, &RETURN.repeat(2));
        look(m, Checks { symbols: vec![code("routine", DATA, 4)], ..Checks::default() }, 40).0
    };
    assert_eq!(run(true), [Kind::WroteCode]);
    assert_eq!(run(false), []);
}

#[test]
fn writing_over_constants_in_use_is_found() {
    let run = |read_first: bool| {
        let first = if read_first { load(2, 0) } else { NOTHING.to_vec() };
        let table = DATA..DATA + 16;
        kinds_of(&[set(0, DATA), set(1, 5), first, store(0, 1)], Checks { read_only: vec![table.clone()], loaded: vec![table], ..Checks::default() })
    };
    assert_eq!(run(true), [Kind::WroteReadOnly]);
    assert_eq!(run(false), []);
}

#[test]
fn a_word_the_chip_refuses_is_found() {
    assert_eq!(kinds_of(&[vec![0x00, 0xe8, 0x01, 0x1e]], Checks::default()), [Kind::IllegalInstruction]);
}

#[test]
fn code_outside_the_limits_the_firmware_set_is_found() {
    let run = |end: u32| {
        let mut m = simple(&[NOTHING.to_vec()]);
        for high in [0x1eee380, 0x1eee388] {
            m.soc.write32(high + 4, XIP_BASE);
            m.soc.write32(high, XIP_BASE + end);
        }
        look(m, Checks::default(), 20).0
    };
    assert_eq!(run(1), [Kind::OutsideCodeLimits]);
    assert_eq!(run(0x100), []);
}

#[test]
fn a_stack_past_its_end_is_found_and_its_depth_is_told() {
    let run = |low: u32| {
        let limits = vec![StackLimit { name: "main".into(), low, high: STACK }];
        look(simple(&[PUSH.repeat(10)]), Checks { stack_limits: limits, ..Checks::default() }, 40)
    };
    assert_eq!(run(STACK - 32).0, [Kind::StackOverflow]);
    let (kinds, m) = run(STACK - 40);
    assert_eq!(kinds, []);
    let deepest = &m.stacks()[0];
    assert_eq!((deepest.core, deepest.interrupt_level, deepest.depth(), deepest.pc), (0, None, 40, XIP_BASE + 18));
}

#[test]
fn the_step_into_the_program_goes_on_with_the_other_stack() {
    let mut m = simple(&[[RETURN_FROM_INTERRUPT.to_vec(), PUSH.repeat(4)].concat()]);
    (m.cpu.user, m.cpu.usp, m.cpu.sreg_store[1]) = (false, STACK - 64, XIP_BASE + 2);
    let limits = vec![StackLimit { name: "program".into(), low: STACK - 96, high: STACK - 64 }, StackLimit { name: "interrupts".into(), low: STACK - 64, high: STACK }];
    let (kinds, m) = look(m, Checks { stack_limits: limits, ..Checks::default() }, 40);
    assert_eq!(kinds, []);
    assert_eq!(m.stacks().iter().map(|s| (s.from, s.depth())).max_by_key(|s| s.1), Some((STACK - 64, 16)));
}

#[test]
fn a_stack_that_reaches_an_object_is_found_without_limits() {
    let run = |object: u32| look(simple(&[PUSH.repeat(10)]), Checks { symbols: vec![data("table", object, 16)], ..Checks::default() }, 40).0;
    assert_eq!(run(STACK - 48), [Kind::StackOverflow]);
    assert_eq!(run(STACK - 80), []);
}

#[test]
fn the_calls_down_to_the_deepest_point_are_told() {
    let outer = [PUSH.to_vec(), call(1), REST.to_vec()].concat();
    let inner = [PUSH.to_vec(), REST.to_vec()].concat();
    let start = [set(0, XIP_BASE + 0x100), set(1, XIP_BASE + 0x200), call(0)].concat();
    let (kinds, m) = look(program(&[(0, start), (0x100, outer), (0x200, inner)]), Checks::default(), 40);
    assert_eq!(kinds, []);
    let deepest = &m.stacks()[0];
    assert_eq!((deepest.depth(), &deepest.calls[..]), (8, &[XIP_BASE + 0x102, XIP_BASE + 12][..]));
}

fn with_timer(main: Vec<u8>, handler: Vec<u8>, period: u32) -> Machine {
    let acknowledge = [store(5, 7), RETURN_FROM_INTERRUPT.to_vec()].concat();
    let mut m = program(&[(0, main), (HANDLER, [handler, acknowledge].concat())]);
    m.soc.write32(0x1eef100 + 7 * 4, 0x3 << 28);
    m.soc.write32(crate::VEC_BASE + 4 * 63, XIP_BASE + HANDLER);
    m.soc.write32(0x10908, period);
    m.soc.write32(0x10900, 1);
    (m.cpu.regs[5], m.cpu.regs[7]) = (0x10900, 0x4001);
    m.cpu.ie = true;
    m.cpu.sreg_store[0] |= 0x100;
    m
}

fn counted_in_both(guarded: bool) -> Machine {
    let change = [load(1, 0), count(1), store(0, 1)].concat();
    let body = if guarded { [INTERRUPTS_OFF.to_vec(), change, INTERRUPTS_ON.to_vec()].concat() } else { change };
    let mut m = with_timer([set(0, DATA), forever(&body)].concat(), store(0, 6), 10);
    m.cpu.regs[0] = DATA;
    m
}

fn neighbouring_bytes_counted(handler_takes: u32) -> Machine {
    let byte = |loads: bool, index: u8, r: u8| vec![0xd8, 0xee, if loads { 0 } else { 1 }, r << 4 | index];
    let change = [byte(true, 2, 1), count(1), byte(false, 2, 1)].concat();
    let mut m = with_timer([set(0, DATA), set(2, 0), forever(&change)].concat(), byte(false, 3, 6), 10);
    (m.cpu.regs[0], m.cpu.regs[3]) = (DATA, handler_takes);
    m
}

#[test]
fn a_handler_writing_the_byte_beside_it_undoes_nothing() {
    assert_eq!(look(neighbouring_bytes_counted(1), data_loaded(), 5_000).0, []);
    assert_eq!(look(neighbouring_bytes_counted(0), data_loaded(), 5_000).0, [Kind::LostUpdate]);
}

fn data_loaded() -> Checks { Checks { loaded: vec![DATA..DATA + 64], ..Checks::default() } }

#[test]
fn a_change_an_interrupt_can_undo_is_found() {
    assert_eq!(look(counted_in_both(false), data_loaded(), 5_000).0, [Kind::LostUpdate]);
    assert_eq!(look(counted_in_both(true), data_loaded(), 5_000).0, []);
}

#[test]
fn an_interrupt_kept_waiting_and_one_that_came_twice_are_found() {
    let checks = || Checks { late_us: 5.0, ..Checks::default() };
    let long = |off: [u8; 2]| [off.to_vec(), NOTHING.repeat(5_000), INTERRUPTS_ON.to_vec(), REST.to_vec()].concat();
    let mut held = with_timer(vec![], vec![], 30);
    held.soc.xip = [long(INTERRUPTS_OFF), NOTHING.repeat(0x100)].concat();
    let handler = held.soc.xip.len() as u32;
    held.soc.xip.extend([store(5, 7), RETURN_FROM_INTERRUPT.to_vec()].concat());
    held.soc.write32(crate::VEC_BASE + 4 * 63, XIP_BASE + handler);
    let (kinds, m) = look(held, checks(), 8_000);
    assert_eq!(kinds, [Kind::InterruptLate, Kind::InterruptLost]);
    let timer = &m.interrupts()[0];
    assert_eq!((timer.source, timer.name.as_str()), (63, "TIMER5"));
    assert!(timer.longest_wait_us > 10.0 && timer.again_before_service > 0 && timer.held_up_by.contains("0x02000000"), "{timer:?}");
    let (kinds, m) = look(with_timer(REST.to_vec(), vec![], 30), checks(), 8_000);
    assert_eq!(kinds, []);
    assert!(m.interrupts()[0].taken >= 5 && m.interrupts()[0].longest_wait_us < 1.0);
}

fn both_cores(first: Vec<u8>, second: Vec<u8>) -> Machine {
    let start = [set(2, SECOND_CORE_ENTRY), set(3, XIP_BASE + SECOND_CORE), store(2, 3), set(2, RELEASE), set(3, 8), store(2, 3), set(0, DATA)].concat();
    program(&[(0, [start, forever(&first)].concat()), (SECOND_CORE, [set(0, DATA), forever(&second)].concat())])
}

#[test]
fn both_cores_counting_without_a_lock_is_a_race_and_with_the_lock_it_is_none() {
    let change = [load(1, 0), count(1), store(0, 1)].concat();
    let (kinds, _) = look(both_cores(change.clone(), change.clone()), data_loaded(), 3_000);
    assert!(kinds.contains(&Kind::Race), "{kinds:?}");
    let locked = [LOCK.to_vec(), change, UNLOCK.to_vec()].concat();
    let (kinds, m) = look(both_cores(locked.clone(), locked), data_loaded(), 3_000);
    assert_eq!(kinds, [], "{:?}", m.findings());
}

#[test]
fn a_single_word_one_core_sets_and_the_other_reads_is_only_a_flag() {
    let (kinds, m) = look(both_cores([count(1), store(0, 1)].concat(), load(1, 0)), data_loaded(), 3_000);
    assert_eq!(kinds, [Kind::SharedFlag]);
    assert!(m.findings().iter().all(|f| !f.stops));
}

#[test]
fn several_words_read_while_the_other_core_writes_them_are_told_apart_from_a_flag() {
    let two = |access: fn(u8, u8) -> Vec<u8>, swap: bool| if swap { [access(1, 0), access(3, 2)].concat() } else { [access(0, 1), access(2, 1)].concat() };
    let write = [set(2, DATA + 4), count(1), two(store, false)].concat();
    let read = [set(2, DATA + 4), two(load, true)].concat();
    let (kinds, _) = look(both_cores(write, read), data_loaded(), 3_000);
    assert!(kinds.contains(&Kind::SharedData), "{kinds:?}");
}

#[test]
fn what_ran_is_told_by_address() {
    let (_, m) = look(simple(&[set(0, XIP_BASE + 0x100), goto(0)]), Checks::default(), 10);
    assert_eq!(m.covered(), [XIP_BASE..XIP_BASE + 8, XIP_BASE + 0x100..XIP_BASE + 0x100 + 16]);
}

#[test]
fn a_run_stops_at_the_fault_says_where_and_can_go_on() {
    let mut m = simple(&[set(0, 0x10), set(1, 5), store(0, 1)]);
    m.check(Checks::default());
    let why = m.run(60).unwrap_err();
    assert!(why.contains("NullPage") && why.contains("0x00000010") && why.contains("0x0200000c") && why.contains("core 1"), "{why}");
    m.run(60).unwrap();
    assert_eq!(m.findings().len(), 1);
}

#[test]
fn an_accepted_place_is_left_out() {
    let accepted = vec![(Kind::NullPage, XIP_BASE + 12..XIP_BASE + 14)];
    assert_eq!(kinds_of(&[set(0, 0x10), set(1, 5), store(0, 1)], Checks { accepted, ..Checks::default() }), []);
}

#[test]
fn the_program_runs_the_same_with_and_without_checks() {
    let end = |checked: bool| {
        let mut m = counted_in_both(true);
        m.cpu.jit_on = false;
        if checked { m.check(Checks { stop: false, ..data_loaded() }); }
        m.run(20_000).unwrap();
        (m.cpu.regs, m.cpu.pc, m.cpu.insn_count, m.soc.periph.cycles, m.soc.read32(DATA))
    };
    assert_eq!(end(true), end(false));
}

#[test]
fn turns_are_as_long_as_asked_and_uneven_ones_repeat_with_their_seed() {
    let turns = |turn: u32, uneven: Option<u64>| {
        let mut m = simple(&[]);
        m.check(Checks { turn, uneven, ..Checks::default() });
        let checker = m.check.as_mut().unwrap();
        (0..200).map(|_| checker.next_turn()).collect::<Vec<u32>>()
    };
    assert_eq!(turns(1, None), [1; 200]);
    assert_eq!(turns(0, None), [1; 200]);
    let uneven = turns(8, Some(3));
    assert!((1..=8).all(|n| uneven.contains(&n)) && uneven.iter().all(|n| (1..=8).contains(n)));
    assert_eq!(uneven, turns(8, Some(3)));
    assert_ne!(uneven, turns(8, Some(4)));
}

#[test]
fn checks_that_begin_late_take_all_memory_as_written() {
    let use_it = [set(0, DATA), load(1, 0), load(2, 1)];
    assert!(!kinds_of(&use_it, Checks { all_written: true, ..Checks::default() }).contains(&Kind::UndefinedAddress));
}

#[test]
fn power_lost_makes_all_of_ram_undefined_again() {
    let mut m = simple(&[set(0, DATA), set(1, DATA), store(0, 1)]);
    m.check(Checks::default());
    m.run(20).unwrap();
    assert_eq!(m.check.as_ref().unwrap().undefined.mask(DATA, 4), 0);
    m.checks_lose_power();
    assert_eq!(m.check.as_ref().unwrap().undefined.mask(DATA, 4), !0);
}

#[test]
fn every_pending_source_has_its_place() {
    let mut p = Periph::default();
    assert_eq!(p.pending_sources(), 0);
    p.ilat = 1 << 3;
    assert_eq!(p.pending_sources(), 1 << 123);
}
