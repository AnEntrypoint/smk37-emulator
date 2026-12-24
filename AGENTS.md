# Working here

- The target is our own firmware on Melodee. Other firmwares count only as evidence of how the hardware behaves.
- A change replaces the old text; nothing is kept beside it.
- Upstream files (crates/fm1-*, tools, web, isa, tests, docs/environment.md, isa-notes.md, stock-firmware.md) keep their comments, so that upstream fixes can be
  taken in as patches against commit e8efd2af. Everything of ours is in files of its own, without comments, and touches
  upstream files only with the few lines that connect it.
- Facts from the GPL firmwares and their fact sheets are used as facts; none of their code is copied here. This repository
  stays MIT.
- The tool `smk37` is the one way to play, test and measure; `smk37 help` lists it. A new check becomes a verb or an option of it, not a program of its own.
- On the shared workstation the finished binary runs (`./smk37` fetches it once, `smk37 update` renews it): play, link, single cases, shot and short listens, a few at a time.
  Builds, whole suites, random runs, long loads and checked runs stay in GitHub Actions; there `uses: AnEntrypoint/smk37-emulator/tool@main` puts it on the path.
- Results depend on emulated time only. Real time counts in `play`, `link` and cases against a real MC-420, and there the tool says when it could not keep up.
- While `play`, `link` or a run against an MC-420 is on, every other smk37 on this computer waits (right_of_way.rs): a mark in ~/.cache/smk37 with the process number, for ten minutes after the last touch. They say so in their error output, from "waiting" to "waited n s"; a timeout around them can run out meanwhile. An older smk37 that does not know this gets the lowest priority instead: stopping it would end the shell command around it with code 147. Their results stay the same, for they count emulated time. Every other verb lowers its own priority.
- `play` writes everything done to a steps file; `listen` plays it again exactly. Not kept: what a linked MC-420 sent.
- `smk37 flash` sees the flash after every erase and page program; a cut falls between two of them, and the loader taken from the staged flash has to finish from there.
- `flash --against --erase-ms 300` is the slowest a flash data sheet allows (300 ms a sector, 1.5 s a block). At that, V016 without its mark restarts about every 4 s and never gets past its first start, so V016's own starts there keep the emulator's quick flash.
- `--bootloader` (boot.rs) plays the ROM: after power and after every chip reset it takes the container from flash 0xA0, checks it, copies the payload to 0x01C02000 and jumps there, RAM otherwise kept.
  Its descriptor at r0 has no read callback, which m-bootloader 3.1 does not use; the maker's bootloader would. Compiled code is dropped at each reset, for the application in flash may be another by then.
- `smk37 delay` counts in frames of 544/24 us, not in milliseconds: the chip plays 24 000 000/544 = 44 117.6 frames a second.
- `smk37 time` is described in docs/TIME.md; a test reads the scripts there.
- Firmware packages, flash images and device tokens are never committed.
- A part is changed only with its evidence, and docs/ACCURACY.md is changed in the same commit.
- Nothing is sent to a Pi before a turn is agreed in mc-420's queue.

## Checked runs (`fm1_soc::check`, `fm1_soc::faults`)

- `Machine::check` goes on right after the machine is built: what RAM holds then counts as loaded, everything else as never written.
- A checked run is interpreted, one instruction or pair at a time. Undefined values are followed by running the instruction again with
  other values in the undefined bits; a report comes when an address, a branch or a peripheral depends on them, never for a copy.
- Loads from the unused part of a known stack are taken as defined, for the scans that measure stack use.
- `WroteOutside` needs a store that continues its own stride out of an object into bytes already in use, so clearing and copying at the start stay quiet.
- Own-stack accesses are left out of the race check. DMA counts as writing, its reads are not checked.
- `--check` and `--faults seed` work with every verb that starts a keyboard (examine.rs). Variables and stack ends come from symbols.txt beside the package; without it, writes outside a variable are not seen.
- Two loops write neighbouring variables on purpose and are accepted by name: fm1_cstart clears all of .bss, and the loader of the factory curves writes pads and keys in one loop (smk_trim_key).
- A stop in the first two seconds of interrupts is told but not wrong: the start switches them off for about 90 ms while the Bluetooth part begins.
- The longest turn of the main loop is the longest time between two feeds of the watchdog from the second second on; a firmware that also feeds it elsewhere shows less.
- Faults look at the machine between pieces of a run; the moment is exact to one instruction for planned ones, to 64 while a cut waits for a flash operation.
- `random`: hands.rs plays (weights in hands.tsv, a row of the instrument's map.tsv by its name), truths.rs judges with named checks, shrink.rs makes a find short, written.rs writes it as a case, glass.rs asks the instrument's own reader of the screen. A firmware without `smk_sound` is judged only by missed blocks, pads too bright and halts.
- `random prove` plants one fault for every check. `prove.yml` runs every check nightly, and on a push only the checks whose proving code changed: the check named in a changed truths.rs line, or all checks when shared proof code changed.
- The hint for the next free pad (faint red) moves with what was touched last, so CLEAR ALL and `<` may leave it elsewhere; it is not compared.
- The way back to V016 is judged as the order of writes the restore must keep (0x4000 erased first, written last) and what it must bring; eight faults planted into it are each named by their own line in every run of `flash --against`.
