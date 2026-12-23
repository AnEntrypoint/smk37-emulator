# `smk37 time`

    smk37 time bench.bin bench.sym bench_track 3
    smk37 time bench.bin bench.sym --script bench.script --listing profile.txt --disassembly bench.dis --json

The image is flat and linked at 0x01C00000, where 512 KiB of RAM lie; nothing else is there, and reaching for it is a failure.
The symbols are `objdump -t` or any list with the address first and the name last. Up to four arguments go into r0 to r3: whole
numbers, `0x` numbers, numbers with a point as floats, names of symbols as their address, `$ms` as the clock of the job.

| Line in a script | What it does |
| --- | --- |
| `job name` | starts anew with fresh memory; jobs run beside each other |
| `call f 1 2 as label` | calls and counts under the label, or under the name of the function without one |
| `call f as drawn if 1 else idle` | counts by the bits of the result |
| `... aside` | counted under its label, but neither on the clock nor in the listing |
| `repeat 360`, `repeat while 3`, `repeat for 2000 ms`, `end` | so often; again while the last result has one of the bits; for a time on the clock |
| `every 120 call ...`, `every 10 ms call ...` | in the first and every 120th turn of the repeat around it; when more than that time has passed |
| `if 1 ...`, `unless 3 ...` | by the bits of the last result |
| `pause 500` | microseconds on the clock |
| `send rect pixels` | a piece of the screen (x, y, width, height as bytes; dots as the LCD takes them) goes over the 12 MHz wire, counted as `sent` |
| `picture name` | the screen as name.png in the --out folder |
| `section name` | the counts start anew, memory and clock go on |
| `read symbol:bytes`, `floats symbol:n` | memory into the answer |
| `limit label us` | more than that is a failure |
| `given name a b` ... `end`, `use name 1 2` | lines to use again, `$a` and `$b` filled in |

`--json` has for every job its sections with `took_us` and for every label `count`, `sum_us`, `mean_us` and `most_us`, and the functions by share.

## The sound's bench

    given played style busy drums
        job style $style busy $busy drums $drums
        call bench_setup $style $busy aside
        repeat 360
            every 120 call bench_notes $drums as notes aside
            call bench_track 0 as bass
            call bench_track 1 as lead
            call bench_track 2 as stab
            call bench_track 3 as pad
            call bench_track 4 as drums
            call bench_effects as effects
            call bench_mix as mix
        end
    end
    use played 0 1 12
    use played 1 1 12
    use played 2 1 12
    use played 3 1 12
    use played 4 1 12
    use played 5 1 12
    use played 0 0 0
    use played 0 1 4
    use played 0 2 12

Its own runner pins the cost model of upstream e8efd2af; this one has the times measured since, so its numbers differ (drums at most 263 against 288 us in the first job).
It also shares the parts among two cores block by block, which a script cannot. A rough figure from the longest of each part, not the runner's "chip worst",
is drums and stab on one core, pad, bass, lead and effects on the other, then the mix; the largest of all jobs:

    jq '[.jobs[].sections[0].calls | ([.drums.most_us + .stab.most_us, .pad.most_us + .bass.most_us + .lead.most_us + .effects.most_us] | max) + .mix.most_us] | max'

## The screen's bench

    given drawn
        call bench_loops $ms as loops aside
        call bench_view $ms as view
        repeat while 3
            call bench_piece as drawn if 1 else idle
            if 1 send rect pixels
        end
    end
    given plays long
        repeat for $long ms
            call bench_loops $ms as loops aside
            call bench_view $ms as view
            call bench_piece as drawn if 1 else idle
            if 1 send rect pixels
            unless 3 pause 500
        end
    end
    call bench_start 7 aside
    section whole picture
    use drawn
    section seven loops play
    use plays 2000
    picture 01-seven-loops-play
    call bench_knob 3 200 $ms as knob aside
    section a knob touched
    use drawn
