# SMK-37 Elite emulator

An emulator of the M-VAVE SMK-37 Elite that runs its firmware packages unchanged, connects to a real MC-420 as if it were
the keyboard, and plays test scripts against the emulator alone, against aloop, and against the real MC-420.

It is built on [joakimeriksson/fm1-emu](https://github.com/joakimeriksson/fm1-emu) (MIT, Copyright (c) 2026 Joakim Eriksson),
imported at commit e8efd2af90113f96818f20a825807b8f816643ed. Its licence is in [LICENSE](LICENSE), its own description in
[docs/fm1-emu-README.md](docs/fm1-emu-README.md). Left out of the import: its media, papers, release notes, DAW plugin,
SID submodule and FM-1 3D model.

- [docs/ACCURACY.md](docs/ACCURACY.md): every part, the evidence for it, how sure it is, what remains
- [docs/HANDOVER.md](docs/HANDOVER.md): state and next steps
