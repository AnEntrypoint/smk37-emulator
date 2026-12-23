# Working here

- The target is our own firmware on Melodee. Other firmwares count only as evidence of how the hardware behaves.
- A change replaces the old text; nothing is kept beside it.
- Upstream files (crates/fm1-*, tools, web, isa, tests, docs/environment.md, isa-notes.md, stock-firmware.md) keep their comments, so that upstream fixes can be
  taken in as patches against commit e8efd2af. Everything of ours is in files of its own, without comments, and touches
  upstream files only with the few lines that connect it.
- Facts from the GPL firmwares and their fact sheets are used as facts; none of their code is copied here. This repository
  stays MIT.
- Builds and tests run on GitHub Actions. On the workstation only `cargo check`.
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
- Faults look at the machine between pieces of a run; the moment is exact to one instruction for planned ones, to 64 while a cut waits for a flash operation.
