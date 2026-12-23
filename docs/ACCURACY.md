# How true each part is

Sure: high = seen on a unit or in several firmwares; middle = one source or a driver's own numbers; low = a plausible stand-in.
"General" parts serve the FM-1 and the SMK-37 Pro, Elite and MKE-P37 alike. The three SMK names are one keyboard.

| Part | What it does now | Evidence | Sure | What remains |
| --- | --- | --- | --- | --- |
| Processor timing (general) | `strict`, `fm1-core/src/timing.rs`: time of each instruction at 360 MHz, parallel pairs overlap, waits for loads and products used at once, one memory access at a time. 25 to 60 times slower than real time | [pi32v2-isa](https://github.com/jvitkauskas/pi32v2-isa) `hw/smk37-2026-12-10-fp-pairs` (an SMK-37: all 13 patterns reproduced by a test), `hw/fm1-2026-11-15-excprobe` and its table of waits (an FM-1) | single instructions high, whole programs middle | 64-bit multiply-accumulate (4.7 cycles from one FM-1 probe, the plain product takes 2), forward branches (7.5 to 10), `rep` loops, two cores reaching the same RAM |
| Flash cache (general) | 32 KB, 64-byte lines, 1.25 us a miss | two FM-1 probes: 1.29 and 1.33 us | size and miss high, 4 ways assumed | hits cost as RAM here, half of that on the chip |
| Flash window at the start (general) | the application starts with 0x40300 = 1: all of the flash reads deciphered, plain data only after the firmware opened its window | pi32v2-isa `hw/fm1-2026-11-14-bootprobe`: an FM-1 under the maker's loader and under m-bootloader 2.3 | high for the FM-1 | not measured on an SMK-37 |
| Both cores, interrupts, watchdog (general) | upstream's | upstream's tests with released firmwares; a reset through PWR_CON: `fm1_sys.h` (bit 4, cause in 0x100C0 bit 5) | middle | which registers a PWR_CON reset leaves alone: here it does all that PR_PWR's does |
| Audio clock and DMA (general) | 44,117.65 Hz, late halves counted | upstream | high | |
| Key matrix | columns and rows as wired; `--worn`: 0.9 ms bounce, contacts opening one after the other | codes: factory firmware and a unit. Bounce: the drivers' own waits | codes high, bounce low | a recording of a real key |
| Ghosting | possible (`diodes: false`), off | three-key combinations in the factory manual work, so there seem to be diodes | middle | three keys held on a unit |
| Encoders | 4 ms for each contact state, 62 detents a second; `--worn`: 0.9 ms bounce on the contact that moves | upstream; the bounce is the keys' | low | a recording of a real encoder |
| Faders, wheels, pads | `--worn`: 3 counts of noise, end points 7 and 1014, a hard pad hit pulls the faders by up to 12 | rest values from a unit; an Elite port reported the pull, its size is a guess | low | readings from a unit |
| Converter noise (general) | same switch on the FM-1 | as above | low | |
| Pad colours | WS2812 frames decoded; not how bright a value looks, nor the current | a unit | high for the decoding | an Elite port saw ghost pads, flicker and crackle at up to 0xFF a channel and stayed within 0x30; cause not separated |
| Button lights | 19 positions by lit time; SEQ REC and the red of PLAY were exchanged upstream, corrected | `smk_input.h`: both seen lit on a unit | high | |
| Screen and shared bus | SPI time in `strict`, a full picture 77 ms at 12 MHz | the divider | middle | screen and pads driven at the same time |
| Flash (general) | page wrap always; `--worn`: page 0.6 ms, sector 45 ms, block 250 ms, busy bit, commands refused while busy | usual figures of 1 MiB SPI NOR parts, not read from this part's sheet | times low, behaviour high | suspend; reads through the cache while busy |
| Flash port's memory transfers (general) | ADR and CNT move bytes between RAM and flash, also with the two- and four-wire read commands 3B and 6B; done at once | m-bootloader's `platform.rs` and `SPEC.md` 3.4, which run on units | high for reading | the time they take |
| Resources of a package (general) | laid at 0xCB000 on an FM-1, at 0x9F000 on an SMK-37; upstream used the FM-1's place for both, so Melodee had no radio program, factory sounds or font on the SMK | `fm1_flash_map.h`, and Melodee's own refusal | high | |
| Flash identity | B3 60 14 in `smk37`; upstream's SMK board says EB 60 14 | Melodee takes both; the port to the Pro names EB | low | read it from the owner's unit |
| USB | MIDI and sound, by upstream | released firmwares of several makers | middle | |
| USB cable plugged and pulled (general) | `--battery`, step `cable`: without it the controller answers nothing, a pull is seen at the next millisecond | upstream, from Felucca's `usb.c`: the controller stays silent without a cable | middle | what the supply does when the cable goes, how the chip notices it |
| UART sending, MIDI OUT jack (general) | each byte takes its wire time from the divider, `jack_out` has byte and moment, overruns counted; an FM-1 has no pin for it | `smk_uart_tx.h` | high | |
| Bluetooth radio (general) | registers of the baseband as Melodee's driver uses them: advertising, scan answers, a connection as peripheral with windows, channels, acknowledgement, repeats, loss, clock error | `docs/BLE-HW-FACTS.md` of the firmware | middle | encryption, scanning and calling out find nobody, extended advertising, the factory firmware's own stack |
| MC-420's end of the air | discovery, notifications, interval requests; refuses pairing | Bluetooth specification, `ble_gatt.h` of the MC-420 | middle | |
| Checked runs, faults put in (general) | RAM never written, bounds, races, stacks, late interrupts, coverage; power cuts, lost packets, bounce, noise, slow or failing flash from a seed | rules of the program, not of the chip; each has a test with and without the fault; `checks.yml` runs a released firmware | middle | what RAM holds after a real power-up, how a flash page looks after a real cut |
| Calibration of a new keyboard | the maker's default curves at 0xC1000 as V016 writes them, the first eight bytes zero, "trimdat" at 0xC1224 | V016's own first start in the emulator | high | a unit's own curves |
| Boot loader | not run. The unpacked update loader is started as M-Bootloader's specification 6.4 says: context, clocks, request and end of the stream | `docs/SPEC.md` of m-bootloader 3.1 | middle | 3.1 itself runs its stage 0 here and stops in stage 1, for the flash port has no DMA |
