# Hand-over

How true each part is: [ACCURACY.md](ACCURACY.md).

## Programs
- `smk37` (`crates/smk37-live`): `play` (page on 127.0.0.1:8037, link to an MC-420), `probe` (radio check), `meet` (joins an MC-420, plays keys, counts messages by kind).
- `smk37-air` (`crates/smk37-air`): lets this computer's Bluetooth appear as the keyboard. It answers like an MC-420's lab door, so `smk37 play --mc420 127.0.0.1:9403` talks to it.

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
    LAB_TOKEN=... smk37 play package.fwsc --modules modules.bin --mc420 127.0.0.1:9402

It needs an image with the lab door (f3ad75fb) and a turn agreed through its queue file. Not done yet.

## Open
- `smk37-air` has not been on the air. It refuses to start while another program offers a Bluetooth MIDI service, as PipeWire does on this computer.
- The live partner for `smk37-instrument/instrument/cases/partner.rs`, once that repository builds on this emulator.
- `fit.rs` and the jack's clock for the firmware agent.
