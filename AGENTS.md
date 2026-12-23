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
