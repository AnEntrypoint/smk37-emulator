#include <stdio.h>
#include <stdlib.h>
#include <stddef.h>
#include "../smk420/instrument/screen/agree.h"
#include "../smk420/instrument/screen/far.h"
static instrument_t a, b;
static snd_rig_t r, q;
static void load(const char *of, const char *what, void *to, size_t size)
{
    char path[600];
    snprintf(path, sizeof path, "%s-%s.bin", of, what);
    FILE *f = fopen(path, "rb");
    size_t got = f ? fread(to, 1, size, f) : 0;
    if (f) { char one; if (got != size || fread(&one, 1, 1, f)) printf("LAB size of %s is not %u\n", path, (unsigned)size); fclose(f); } else printf("LAB no %s\n", path);
}
static void one(const instrument_t *i, const snd_rig_t *r)
{
    printf("LAB ms %u bpm %u sound %u arps %x repeats %u again %u sustain %u acting %u swapped %u stopped %u take %u soundings %u bring %u store %u kit %d\n", i->ms, i->beat.bpm, i->now.sound, i->now.arps, i->now.repeats, i->again_on, i->sustain, i->acting, i->swapped, i->loops.stopped, i->loops.take, i->loops.soundings, i->bring.state, i->store.state, i->now.value[0][J_KIT]);
    for (uint32_t s = 0; s < SOUND_COUNT; s++) printf("LAB  sound %u is %d reverb %d delay %d feedback %d sustained %08x %08x %08x %08x latch %d\n", s, i->now.value[s][J_SOUND], i->now.value[s][J_REVERB], i->now.value[s][J_DELAY], i->now.value[0][J_FEEDBACK], i->sustained[s < SOUND_DRUMS ? s : 0][0], i->sustained[s < SOUND_DRUMS ? s : 0][1], i->sustained[s < SOUND_DRUMS ? s : 0][2], i->sustained[s < SOUND_DRUMS ? s : 0][3], i->now.value[s][J_ARP_LATCH]);
    for (uint32_t n = 0; n < i->loops.soundings; n++) printf("LAB  sounding part %u note %u pad %u off in %d\n", i->loops.sounding[n].part, i->loops.sounding[n].note, i->loops.sounding[n].pad, (int)(i->loops.sounding[n].off - instrument_tick(i)));
    for (uint32_t k = 0; k < KEY_COUNT; k++) if (i->key[k].count) printf("LAB  key %u holds %u notes of %u, first %u\n", k, i->key[k].count, i->key[k].sound, i->key[k].note[0]);
    for (uint32_t p = 0; p < PHRASE_PLAYERS; p++) if (i->phrases[p].on) printf("LAB  phrase player %u on, key %u sound %u\n", p, i->phrases[p].key, i->phrases[p].sound);
    for (uint32_t n = 0; n < LATER_COUNT; n++) if (i->later[n].waits) printf("LAB  later part %u note %u velocity %u in %d\n", i->later[n].part, i->later[n].note, i->later[n].velocity, (int)(i->later[n].tick - instrument_tick(i)));
    for (uint32_t past = 0; past < 2u; past++) for (uint32_t k = 0; k < SND_KINDS; k++) {
        const snd_part_t *p = past ? &r->past[k] : &r->part[k];
        printf("LAB  %s part %u: count %u held %u keys", past ? "past" : "the", k, p->count, p->held);
        for (uint32_t n = 0; n < p->held; n++) printf(" %u/%u", p->keys[n], p->holds[n]);
        printf(", sustain %.3f mono %u\n", (double)p->patch.sustain, p->patch.mono);
    }
    for (uint32_t n = 0; n < SND_NOTES; n++) { const snd_voice_t *v = &r->voices[n]; if (v->gate || v->part_of_loud || v->loud > 0.0f) printf("LAB  voice %u key %u gate %u source %u wait %u stage %u loud %.4f open %.4f held_for %.3f old %u leaves %u age %u\n", n, v->key, v->gate, v->source, v->wait, v->part_of_loud, (double)v->loud, (double)v->open, (double)v->held_for, v->old, v->leaves, (unsigned)v->age); }
    printf("LAB  reverb frozen %u/%u delay held %u feedback %.3f/%.3f still %u seconds %.3f thrown", r->reverb.frozen, r->reverb.asked.frozen, r->delay.held, (double)r->delay.target[SND_DELAY_FEEDBACK], (double)r->delay.heard[SND_DELAY_FEEDBACK], r->delay.still, (double)r->delay.seconds);
    for (uint32_t t = 0; t < SND_TRACKS; t++) printf(" %x", r->thrown[t]);
    printf(", cloud %.3f shimmer %.3f noise %.3f\n", (double)r->cloud, (double)r->shimmer, (double)r->noise);
}
static float most(const float *v, uint32_t n) { float m = 0; for (uint32_t i = 0; i < n; i++) if (snd_abs(v[i]) > m) m = snd_abs(v[i]); return m; }
static void rig_says(const snd_rig_t *r)
{
    printf("LAB  noise %.5f/%.5f low_cut %u sweeping %u stopping %u stop %.4f loud %.4f ducked %.4f front %u behind %.4f early %u\n", (double)r->noise, (double)r->noise_heard, r->low_cut, r->sweeping, r->stopping, (double)r->stop, (double)r->loud, (double)r->ducked, r->front, (double)r->behind, r->early);
    for (uint32_t g = 0; g < 2u; g++) {
        printf("LAB  page %u:", g);
        for (uint32_t t = 0; t < SND_TRACKS; t++) printf(" %u thin %u wide %u %.6f %.6f;", t, r->page[g].thin[t], r->page[g].wide[t], (double)most(r->page[g].bus[t].left, SND_BLOCK), (double)most(r->page[g].bus[t].right, SND_BLOCK));
        printf(" wet %.6f echo %.6f\n", (double)most(r->page[g].drum_wet, SND_BLOCK), (double)most(r->page[g].drum_echo, SND_BLOCK));
    }
    printf("LAB  returned %.6f %.6f wet %.6f side %.6f echo %.6f shine %.6f kick %.6f late %.6f %.6f soft %.6f %.6f\n", (double)most(r->returned.left, SND_BLOCK), (double)most(r->returned.right, SND_BLOCK), (double)most(r->wet, SND_LOW), (double)most(r->wet_side, SND_LOW), (double)most(r->echo, SND_LOW), (double)most(r->shine, SND_LOW), (double)most(r->kick, SND_BLOCK), (double)most(r->low_was[0], SND_LATE), (double)most(r->full_was[0], SND_LATE), (double)r->soft_was[0][0], (double)r->soft_was[0][1]);
    for (uint32_t t = 0; t < SND_TRACKS; t++) printf("LAB  track %u: filter pos %.4f heard %.4f res %.3f side %d thin %u state %.6f %.6f; drive %.4f/%.4f low %.6f tone %.6f; colour %.4f/%.4f crush %.4f/%.4f hold %.6f filled %u level %.4f\n", t, (double)r->filter[t].position, (double)r->filter[t].heard, (double)r->filter[t].resonance, r->filter[t].side, r->filter[t].thin, (double)most(r->filter[t].state[0], 4), (double)most(r->filter[t].state[1], 4), (double)r->drive[t].target, (double)r->drive[t].heard, (double)most(r->drive[t].low[0], 4), (double)most(r->drive[t].tone, 2), (double)r->colour[t].target, (double)r->colour[t].heard, (double)r->colour[t].crush, (double)r->colour[t].crush_heard, (double)most(r->colour[t].hold, 2), r->colour[t].filled, (double)r->level_heard[t]);
    printf("LAB  all: pos %.4f state %.6f; cut pos %.4f state %.6f %.6f; limiter %.5f %.5f; pulse gate/pump", (double)r->all.position, (double)most(r->all.state[0], 8), (double)r->cut.position, (double)most(r->cut.state[0], 4), (double)most(r->cut.state[1], 4), (double)r->limiter.level, (double)r->limiter.reduction);
    for (uint32_t n = 0; n < sizeof r->pulse / 4u; n++) printf(" %.4f", (double)((const float *)&r->pulse)[n]);
    printf("\n");
    for (uint32_t d = 0; d < SND_DRUMS; d++) { const snd_drum_voice_t *v = &r->drums.voice[d]; if (v->sounds || v->loud > 0 || v->gain > 0) printf("LAB  drum %u sounds %u loud %.6f air %.6f gain %.4f ringing %.4f last %.6f body %.6f choke %.5f swell %.4f\n", d, v->sounds, (double)v->loud, (double)v->air, (double)v->gain, (double)v->ringing, (double)v->last, (double)v->body, (double)v->choke, (double)v->swell); }
    for (uint32_t d = 0; d < SND_DRUMS; d++) { const snd_drum_voice_t *v = &r->drums.voice[d]; if (!v->sounds) continue;
        printf("LAB  drum %u is %s", d, v->of ? "of a kit" : "of none"); printf(" target"); for (uint32_t c = 0; c < SND_DRUM_CONTROLS; c++) printf(" %.4f", (double)v->target[c]);
        printf(" heard"); for (uint32_t c = 0; c < SND_DRUM_CONTROLS; c++) printf(" %.4f", (double)v->heard[c]);
        printf("\nLAB   goal"); for (uint32_t c = 0; c < SND_DRUM_RAMPS; c++) printf(" %.6f", (double)v->plan.goal[c]);
        printf(" ramp"); for (uint32_t c = 0; c < SND_DRUM_RAMPS; c++) printf(" %.6f", (double)v->ramp[c]);
        printf("\nLAB   colour %.9f %.9f band %.6f %.6f drop %.6f snap %.6f velocity %.4f noise %.4f click %.4f planned %x fresh %u looped %u turned %u moving %u rises %u group %u shaped %u leaves %u late %u other %u burst %u phase %u\n", (double)v->colour[0], (double)v->colour[1], (double)v->band[0], (double)v->band[1], (double)v->drop, (double)v->snap, (double)v->velocity, (double)v->plan.noise, (double)v->plan.click, v->planned, v->fresh, v->looped, v->turned, v->moving, v->rises, v->group, v->shaped, v->leaves, v->late, v->other, v->burst_left, v->phase);
        printf("LAB   falls"); for (uint32_t f = 0; f < 6u; f++) printf(" %.9f/%.9f", (double)v->plan.each[f], (double)v->plan.falls[f][2]); printf(" live %u crowded %u dull %x making %u hurried %u now %u when %u\n", r->drums.live, r->drums.crowded, r->drums.dull, r->drums.making, r->drums.hurried, r->drums.now, v->when);
    }
    printf("LAB  rumble %.4f %.4f sounding %x used %x %x\n", (double)r->drums.rumble.amount, (double)r->drums.rumble.heard, r->drums.sounding, r->drums.used[0], r->drums.used[1]);
}
static void sides(const char *of, const instrument_t *i)
{
    uint32_t full = 0, plays_ = 0, far = 0;
    for (uint32_t p = 0; p < LOOP_COUNT; p++) { full |= (uint32_t)loop_full(&i->loops.loop[p]) << p; plays_ |= (uint32_t)loop_sounds(&i->loops.loop[p]) << p; far |= (uint32_t)(i->far.state[p] != FAR_IS_EMPTY) << p; }
    printf("LAB %s: ms %u side %u mc_there %d port %u up %x held %x hold %u loops %04x play %04x far %04x stopped %u take %u notice %u store %u bring %u dead %u route far %u out %u low %u keys", of, i->ms, i->controls.side, mc_there(i), i->link.port, i->link.up, i->controls.held, controls_hold(&i->controls), full, plays_, far, i->loops.stopped, i->loops.take, i->notice, i->store.state, i->bring.state, i->dead, i->route.far, i->route.out, i->route.drums_low);
    for (uint32_t k = 0; k < KEY_COUNT; k++) if (i->key[k].count) printf(" %u", k);
    printf("\n");
}
static void outline(const char *of, const char *with)
{
    static screen_live_t x, y;
    load(of, "live", &x, sizeof x); load(with, "live", &y, sizeof y);
    for (uint32_t p = 0; p < LOOP_COUNT; p++) for (uint32_t n = 0; n < sizeof x.outline[p]; n++) if (x.outline[p][n] != y.outline[p][n]) printf("LAB  outline of loop %u part %u: %u and %u\n", p + 1, n, x.outline[p][n], y.outline[p][n]);
    for (uint32_t p = 0; p < LOOP_COUNT; p++) if (a.loops.loop[p].chain < CHAIN_COUNT) { const chain_t *c = &a.loops.chain[a.loops.loop[p].chain], *d = b.loops.loop[p].chain < CHAIN_COUNT ? &b.loops.chain[b.loops.loop[p].chain] : c; printf("LAB  loop %u content %u chain %u/%u count %u/%u position %u/%u\n", p + 1, a.loops.loop[p].content, a.loops.loop[p].chain, b.loops.loop[p].chain, c->count, d->count, loop_position(&a.loops.loop[p], instrument_tick(&a)) % loop_period(&a.loops.loop[p]), loop_position(&b.loops.loop[p], instrument_tick(&b)) % loop_period(&b.loops.loop[p])); }
}
static void loop_says(const instrument_t *i, uint32_t pad)
{
    const loop_t *p = &i->loops.loop[pad];
    printf("LAB   loop %u state %u content %u copied %u room %u length %u quantise %u swing %u speed %d transpose %d held %d since %d before %d start %u born %u chain %u waits %u turn in %d changes %u own", pad + 1, p->state, p->content, p->copied, p->room, p->note_length, p->quantise, p->swing, p->speed, p->transpose, p->held, (int)(instrument_tick(i) - p->origin), (int)(instrument_tick(i) - p->before), p->start, p->born, p->chain, i->loops.waits >> pad & 1u, (int)(i->loops.turn_at[pad] - instrument_tick(i)), i->loops.changes >> pad & 1u);
    for (uint32_t o = 0; o < OWN_COUNT; o++) printf(" %d", p->own[o]);
    printf("\n");
}
static void line_says(const instrument_t *i, const line_t *e)
{
    printf("LAB   line key %u pad %u state %u born %u gone %u woke %u slept %u kept %u loop_born %u nodes %u span %u live %d before %d out %d touched %u taking %u\n", e->key, e->pad + 1, e->state, e->born, e->gone, e->woke, e->slept, e->kept, e->loop_born, e->nodes, e->span, e->live, e->before, e->out, e->touched, e->taking);
}
static void two(void)
{
    printf("LAB ms %u %u stopped %u %u step %u %u swapped %u %u backs %u %u changes %u %u automation %u %u\n", a.ms, b.ms, a.loops.stopped, b.loops.stopped, a.loops.step, b.loops.step, a.swapped, b.swapped, a.loops.backs, b.loops.backs, a.changes, b.changes, a.automation, b.automation);
    for (uint32_t s = 0; s < SOUND_COUNT; s++) for (uint32_t j = 0; j < J_COUNT; j++) if (a.now.value[s][j] != b.now.value[s][j]) printf("LAB  sound %u job %u %s: %d and %d, rests at %d\n", s, j, JOB[j].name, a.now.value[s][j], b.now.value[s][j], set_base(&a.now, s, j));
    for (uint32_t d = 0; d < KIT_DRUMS; d++) for (uint32_t c = 0; c < CONTROL_COUNT; c++) if (a.now.drum[d][c] != b.now.drum[d][c]) printf("LAB  drum %u control %u: %d and %d\n", d, c, a.now.drum[d][c], b.now.drum[d][c]);
    if (memcmp(&a.now.playing, &b.now.playing, sizeof a.now - offsetof(set_t, playing))) printf("LAB  the rest of the set differs: arps %x %x chords %x %x repeats %u %u\n", a.now.arps, b.now.arps, a.now.chords, b.now.chords, a.now.repeats, b.now.repeats);
    for (uint32_t pad = 0; pad < LOOP_COUNT; pad++) {
        loop_t x = a.loops.loop[pad], y = b.loops.loop[pad];
        int waits = ((a.loops.waits ^ b.loops.waits) >> pad | (a.loops.changes ^ b.loops.changes) >> pad) & 1u;
        x.origin = y.origin; x.before = y.before; x.chain = y.chain;
        if (waits || memcmp(&x, &y, sizeof x)) { loop_says(&a, pad); loop_says(&b, pad); }
    }
    for (uint32_t n = 0; n < LINE_COUNT; n++) {
        const line_t *e = &a.lines.line[n], *o = lines_find(&b.lines, e->key);
        if (e->state != LINE_ON) continue;
        if (!o) { printf("LAB  a line that does not come back:\n"); line_says(&a, e); for (uint32_t m = 0; m < LINE_COUNT; m++) if (b.lines.line[m].state && b.lines.line[m].key == e->key) line_says(&b, &b.lines.line[m]); }
        else if (o->span != e->span || o->nodes != e->nodes || o->pad != e->pad) { printf("LAB  a line that is another:\n"); line_says(&a, e); line_says(&b, o); }
        else if (value_at(&a, e->key) != value_at(&b, e->key)) { printf("LAB  a line with another value %d and %d:\n", value_at(&a, e->key), value_at(&b, e->key)); line_says(&a, e); line_says(&b, o); }
    }
    for (uint32_t n = 0; n < LINE_COUNT; n++) if (b.lines.line[n].state == LINE_ON && !lines_find(&a.lines, b.lines.line[n].key)) { printf("LAB  a line that was not there:\n"); line_says(&b, &b.lines.line[n]); }
}
int main(int count, char **words)
{
    if (count == 4) { load(words[1], "instrument", &a, sizeof a); sides(words[2], &a); return 0; }
    load(words[1], "instrument", &a, sizeof a); load(words[1], "rig", &r, sizeof r);
    if (count < 3) { one(&a, &r); rig_says(&r); return 0; }
    load(words[2], "instrument", &b, sizeof b); load(words[2], "rig", &q, sizeof q);
    two();
    outline(words[1], words[2]);
    return 0;
}
