# Hand-over

How true each part is: [ACCURACY.md](ACCURACY.md).

## The tool
- `smk37` (`crates/smk37-live`, launcher `./smk37`, linked from ~/.local/bin): `smk37 help` is the list. Firmware and tool are fetched once into ~/.cache/smk37. A binary in ~/.cache/smk37/tool/here goes before the fetched one until `smk37 update`.
- In a workflow: `uses: AnEntrypoint/smk37-emulator/tool@main`.
- `smk37-air` (`crates/smk37-air`): lets this computer's Bluetooth appear as the keyboard. It answers like an MC-420's lab door, so `smk37 play --mc420 127.0.0.1:9403` talks to it.
- `play` and `run` were first tried on 2026-12-23 with run 51343717054 of our firmware, the SMK-420 (AnEntrypoint/SMK-420, checkout /data/workspace/smk37-instrument): real time with 28 % to spare on the shared workstation; its cases still fail, since that build has little of the control map.

## Pieces
- `run` keeps what it learns about a build (drums, pitch) in ~/.cache/smk37/known, by tool and build, and plays each case in a copy of the process forked after the start (`apart.rs`); not with `--check`, a real MC-420, cold cases or preset faders. Results were the same line by line, with 40 % less time.
- Radio at register level and the MC-420's end of it: `fm1-soc/src/radio.rs`, `central.rs`. Off until `Soc::radio_on`.
- Contacts, noise, end points, flash times: `Soc::make_real`. Off until asked for.
- Jack bytes with their moments: `periph.jack_out`.
- Link to an MC-420: `smk37-live/src/tie.rs` works on any `Soc`; `pace.rs` keeps real time and counts what is lost.
- Other repositories: `uses: AnEntrypoint/smk37-emulator@main` puts the emulator beside the checkout.

## Proven in Actions
- `emulator.yml`: Melodee 2.0.0-beta.1 for the Elite advertises, links with 247-byte attributes at 11.25 ms, sends and receives notes; 1,942 events, none missed; also with `--worn --loss 0.05`. A key is on the air 12 to 35 ms after the press.
- `together.yml`: the emulated keyboard beside the MC-420's own program, built from its main branch: traffic, then `cases/link.case` (link lost during a take, either side restarted) over a good link and with 5 % loss. Its last run says whether it holds. Here: `tools/meet.sh folder`, with meeting/{smk37,aloop,package.fwsc,symbols.txt} and mc-420 in the folder; `tools/aloop.sh folder start|stop|restart` runs that program alone. `mc agrees` compares what the keyboard believes (addresses from `tools/told.sh`) with the MC-420's status: states, volumes, places, tempo; the computer's own delay is taken out. State on 2026-12-23, evening: the MC-420 (d2122b37 and later) says at which beat a place was true. With link3 and link4 (d5ba8b6) the case `both-sides-agree-while-it-is-played` fails in some runs even over a good link, up to 2 beats off, because the keyboard compares that beat with its own steered one, which is still out of phase after the first loop; a632a32d6dadcda1b has the evidence and the fix is to come. Until then the `--stalls 0.05` runs prove nothing. A failure also says when this computer fell behind, as the comparison is only fair while it keeps pace. `an-input-held-changes-no-other-knob` fails with d2122b37 and passes with 3712b077. From mc-420 395df3cf on PITCH (VALUES slot 6) rests at 64 and a fresh MC-420 must show 0 on the keyboard. `--check` reads `jobs_count` (pieces of a block done twice, never, or not readable) and fails when one is not zero; `--turn 1` lets the cores take turns after every instruction (1,024 without it, 32 with `--check`), `--uneven seed` after changing numbers of them; `--from ms` begins the checks only then and takes all memory as written. `load [names]` plays only the sets whose name contains a word, also with `--turn`. Strikes are judged with 200 ms of sound on both sides of a recording (`Around` in `hear.rs`; the sound after it comes from a copy of the process, so the case's own time does not change). `onsets N every` on a recording of whole rounds, `onsets at`, `has … at` and `repeats every` from 1,000 ms on also look 100 ms past each end: a strike there and its repeat one round later count once, and one without the other is told as missing. Places are counted in the length of the recording. A drum whose wave repeats exactly is known by laying that wave over the sound (size and likeness, `Drum` and `Laid` in `hear.rs`); one with noise in it by its colour, all its strong bands present. After a turned control the reference is struck alone in a copy of the process, with everything else let go and stopped. What cannot be told makes the line `not known` (`????`): neither right nor wrong, but not passed either, exit code 1. `cases/ears.case` plays the proofs on our newest build (`ears.yml`). Strikes in no named place are always told; for `onsets at` they are wrong when the sound grows louder there by 2 dB over 40 ms, which a note's end does not. Every such line says whether it was judged past both ends, past the end only or on the recording alone, and the run ends with their numbers (`strikes` in --json). Nothing is asked of the 100 ms before when something was pressed or turned within 600 ms, nor of either side when something is played during the recording. Missed blocks are judged by the stores themselves (`fm1-soc/src/converter.rs`), proven with `examples/held_back <package>`, which also says in how many holds the firmware's counter disagrees. `examples/first_second <package>` looks for sound in the first 1.5 s after a first start, a restart in a chord and a start with used flash. `screen noted [over ms]` keeps the picture and leaves out what moves by itself in that time (500 ms), `screen changes [within n ms]` and `screen as noted` compare pixels, 12 or more count. `knobs noted` keeps what all knobs show, `knobs K2-K8 as noted` compares. An idle link costs 108 packets, 1.7 kB, in 30 s.

## With a real MC-420

    ssh -N -L 9402:127.0.0.1:9402 root@<mc-420>
    LAB_TOKEN=... smk37 play --mc420 127.0.0.1:9402

It needs an image with the lab door (f3ad75fb) and a turn agreed through its queue file. Not done yet.

## Open
- `smk37-air` has not been on the air. It refuses to start while another program offers a Bluetooth MIDI service, as PipeWire does on this computer.
- V016 (read in its code, to be played through by `smk37 flash`): it keeps the calibration at 0xC1000 if "trimdat" is at 0xC1224 and the pedal's curve rises; without "usrdata" at 0xEAFF8 it erases 0xC0000-0xDFFFF and sets its own area up afresh.
- `--bootloader file` starts through a real bootloader (`smk37-live/src/boot.rs`, the flash port's memory transfers); compiled and proven only once verbs.yml is green on it.
- The SMK-420 links from 9900747 on. For 2 s after a link begins its pads do nothing on purpose, so cases with an MC-420 begin 3.2 s after joining.
- `smk37 load` judges the longest block on each core against half a block (362 us). Core 1 is worked out from the jobs until the firmware counts it (a part `far` at the end of `instrument_cost`).
