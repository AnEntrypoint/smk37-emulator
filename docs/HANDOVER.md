# Hand-over

How true each part is: [ACCURACY.md](ACCURACY.md).

## The tool
- `smk37` (`crates/smk37-live`, launcher `./smk37`, linked from ~/.local/bin): `smk37 help` is the list. Firmware and tool are fetched once into ~/.cache/smk37. A binary in ~/.cache/smk37/tool/here goes before the fetched one until `smk37 update`.
- In a workflow: `uses: AnEntrypoint/smk37-emulator/tool@main`.
- `smk37-air` (`crates/smk37-air`): lets this computer's Bluetooth appear as the keyboard. It answers like an MC-420's lab door, so `smk37 play --mc420 127.0.0.1:9403` talks to it.
- `play` and `run` were first tried on 2026-12-23 with run 51343717054 of our firmware, the SMK-420 (AnEntrypoint/SMK-420, checkout /data/workspace/smk37-instrument): real time with 28 % to spare on the shared workstation; its cases still fail, since that build has little of the control map.

## Pieces
- Radio at register level and the MC-420's end of it: `fm1-soc/src/radio.rs`, `central.rs`. Off until `Soc::radio_on`.
- Contacts, noise, end points, flash times: `Soc::make_real`. Off until asked for.
- Jack bytes with their moments: `periph.jack_out`.
- Link to an MC-420: `smk37-live/src/tie.rs` works on any `Soc`; `pace.rs` keeps real time and counts what is lost.
- Other repositories: `uses: AnEntrypoint/smk37-emulator@main` puts the emulator beside the checkout.

## Proven in Actions
- `emulator.yml`: Melodee 2.0.0-beta.1 for the Elite advertises, links with 247-byte attributes at 11.25 ms, sends and receives notes; 1,942 events, none missed; also with `--worn --loss 0.05`. A key is on the air 12 to 35 ms after the press.
- `together.yml`: the emulated keyboard beside the MC-420's own program, built from its main branch. Its last run says whether it holds.

## With a real MC-420

    ssh -N -L 9402:127.0.0.1:9402 root@<mc-420>
    LAB_TOKEN=... smk37 play --mc420 127.0.0.1:9402

It needs an image with the lab door (f3ad75fb) and a turn agreed through its queue file. Not done yet.

## Open
- `smk37-air` has not been on the air. It refuses to start while another program offers a Bluetooth MIDI service, as PipeWire does on this computer.
- V016 (read in its code, to be played through by `smk37 flash`): it keeps the calibration at 0xC1000 if "trimdat" is at 0xC1224 and the pedal's curve rises; without "usrdata" at 0xEAFF8 it erases 0xC0000-0xDFFFF and sets its own area up afresh.
- `--bootloader file` starts through a real bootloader (`smk37-live/src/boot.rs`, the flash port's memory transfers); compiled and proven only once verbs.yml is green on it.
- No build of the SMK-420 up to 16874da links to an MC-420: `instrument/controls/far.h` is not called from the firmware, so it never says HELLO, and nothing switches its radio on. The cases with an MC-420 wait for that.
- `smk37 load` judges the longest block on each core against half a block (362 us). Core 1 is worked out from the jobs until the firmware counts it (a part `far` at the end of `instrument_cost`).
- The MC-420's program beside `run` over a good and a poor link, with restarts on both sides (artifact aloop-x86_64-ubuntu of mc-420's wifi-clock runs).
