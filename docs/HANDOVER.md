# Hand-over

`smk37` in `crates/smk37-live`: `play` (page on 127.0.0.1:8037, link to an MC-420), `probe` (radio check used by Actions).
How true each part is: [ACCURACY.md](ACCURACY.md).

## Done
- Radio at register level and the MC-420's end of it: `fm1-soc/src/radio.rs`, `central.rs`. Off until `Soc::radio_on`.
- Contacts, noise, end points, flash times: `Soc::make_real`. Off until asked for.
- Jack bytes with their moments: `periph.jack_out`.
- Link to an MC-420 over its lab door (its `docs/LAB-KEYBOARD.md`, there since f3ad75fb). Token in `LAB_TOKEN`.

    ssh -N -L 9402:127.0.0.1:9402 root@<mc-420>
    LAB_TOKEN=... smk37 play package.fwsc --modules modules.bin --mc420 127.0.0.1:9402

## Open
- See the last Actions run for what has been proven. Nothing has been linked to a real MC-420 yet: it needs an image with f3ad75fb and a turn agreed through its queue file.
- The computer's own Bluetooth as the keyboard.
- The runner for `smk37-instrument/instrument/cases`, with the three targets. The firmware does not have those controls or its `shown` structure yet.
- `fit.rs` and the jack's clock for the firmware agent.
