# SMK-37 Elite emulator

Runs the firmware packages of the M-VAVE SMK-37 Elite unchanged, connects to a real MC-420 as if it were the keyboard, and is
the machine on which our own firmware (the [SMK-420](https://github.com/AnEntrypoint/SMK-420), on Melodee) is
proven before anybody flashes it. The Pro and the MKE-P37 are the same keyboard under other names.

The finished tool for Linux on x86-64 (glibc 2.35 or newer), built by Actions from the newest main:

    curl -fL https://github.com/AnEntrypoint/smk37-emulator/releases/download/tool/smk37-x86_64.xz | xz -d > smk37 && chmod +x smk37
    ./smk37 package.fwsc play
    ./smk37 package.fwsc run ready --cases cases
    ./smk37 help

In a workflow: `uses: AnEntrypoint/smk37-emulator/tool@main` puts it on the path without a build.

- [docs/ACCURACY.md](docs/ACCURACY.md): every part, the evidence for it, how sure it is, what remains
- [docs/HANDOVER.md](docs/HANDOVER.md): state and next steps

Built on [joakimeriksson/fm1-emu](https://github.com/joakimeriksson/fm1-emu/tree/e8efd2af90113f96818f20a825807b8f816643ed)
(MIT, Copyright (c) 2026 Joakim Eriksson, [LICENSE](LICENSE)), whose README there describes its own programs.
