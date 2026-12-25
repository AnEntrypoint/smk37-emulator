p='smk420/instrument/screen/agree.h'; s=open(p).read()
a="    uint32_t unlike = read_again(s, glass, &x, &y), on_wire = read_wire(s, glass);\n"
assert a in s
s=s.replace(a,a+'''    static uint32_t lab_told;
    if (unlike && !on_wire && lab_told++ % 40u < 2u) {
        fprintf(stderr, "LAB ms %u unlike %u first %d,%d glass %04x beat %d row %u many %u items %u\\n", ms, unlike, x, y, glass[y * READ_SIDE + x], (int)i->ms, s->row, s->many, s->items);
        for (uint32_t n = 0; n < s->items; n++) { const stage_item_t *t = &s->item[n]; if (x >= t->x && x < t->x + t->w && y >= t->y && y < t->y + t->h) fprintf(stderr, "LAB  item %u kind %u at %u,%u %ux%u sign %u style %u align %u lit %u count %u ink %04x paper %04x v %d rest %d at %d extra %08x known at %d\\n", n, t->kind, t->x, t->y, t->w, t->h, t->sign, t->style, t->align, t->lit, t->count, t->ink, t->paper, t->v, t->rest, t->at, t->extra, s->known[n].at); }
        fprintf(stderr, "LAB  column of the glass from %d:", y - 6 < 0 ? 0 : y - 6);
        for (int32_t k = y - 6 < 0 ? 0 : y - 6; k < y + 20 && k < 240; k++) fprintf(stderr, " %04x", glass[k * READ_SIDE + x]);
        fprintf(stderr, "\\n");
    }
''')
open(p,'w').write(s)
