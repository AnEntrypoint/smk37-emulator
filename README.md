# SMK-37 Elite emulator

Runs the firmware packages of the M-VAVE SMK-37 Elite unchanged, connects to a real MC-420 as if it were the keyboard, and is
the machine on which our own firmware ([smk37-instrument](https://github.com/AnEntrypoint/smk37-instrument), on Melodee) is
proven before anybody flashes it. The Pro and the MKE-P37 are the same keyboard under other names.

    cargo build --release -p smk37-live
    target/release/smk37 play package.fwsc --modules modules.bin      # a page to play it, on 127.0.0.1:8037
    target/release/smk37 probe package.fwsc --modules modules.bin     # does its Bluetooth link hold?

- [docs/ACCURACY.md](docs/ACCURACY.md): every part, the evidence for it, how sure it is, what remains
- [docs/HANDOVER.md](docs/HANDOVER.md): state and next steps

Built on [joakimeriksson/fm1-emu](https://github.com/joakimeriksson/fm1-emu/tree/e8efd2af90113f96818f20a825807b8f816643ed)
(MIT, Copyright (c) 2026 Joakim Eriksson, [LICENSE](LICENSE)), whose README there describes its own programs.
