# How true each part is

Sure: high = seen on a unit or in several firmwares; middle = one source or a driver's own numbers; low = a plausible stand-in.
"General" parts serve the FM-1 and the SMK-37 Pro, Elite and MKE-P37 alike. The three SMK names are one keyboard.

| Part | What it does now | Evidence | Sure | What remains |
| --- | --- | --- | --- | --- |
| Processor timing, flash cache (general) | `strict`: measured cost per instruction, cache misses; 25 to 60 times slower than real time | upstream's measurements on an FM-1 | middle | a measurement on an Elite |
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
| Resources of a package (general) | laid at 0xCB000 on an FM-1, at 0x9F000 on an SMK-37; upstream used the FM-1's place for both, so Melodee had no radio program, factory sounds or font on the SMK | `fm1_flash_map.h`, and Melodee's own refusal | high | |
| Flash identity | B3 60 14 in `smk37`; upstream's SMK board says EB 60 14 | Melodee takes both; the port to the Pro names EB | low | read it from the owner's unit |
| USB | MIDI and sound, by upstream | released firmwares of several makers | middle | |
| UART sending, MIDI OUT jack (general) | each byte takes its wire time from the divider, `jack_out` has byte and moment, overruns counted; an FM-1 has no pin for it | `smk_uart_tx.h` | high | |
| Bluetooth radio (general) | registers of the baseband as Melodee's driver uses them: advertising, scan answers, a connection as peripheral with windows, channels, acknowledgement, repeats, loss, clock error | `docs/BLE-HW-FACTS.md` of the firmware | middle | encryption, scanning and calling out find nobody, extended advertising, the factory firmware's own stack |
| MC-420's end of the air | discovery, notifications, interval requests; refuses pairing | Bluetooth specification, `ble_gatt.h` of the MC-420 | middle | |
| Boot loader | not run | | | start of the unpacked update loader by hand only |
