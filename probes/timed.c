enum { SIDE = 240, ROWS = 20, BLOCK = 32 };
float wave[BLOCK];
unsigned char rect[4];
unsigned short pixels[SIDE * ROWS];
static float held[8];
static unsigned row, colour;

void setup(unsigned which)
{
    for (unsigned i = 0; i < 8; i++) held[i] = 0.0f;
    for (unsigned i = 0; i < BLOCK; i++) wave[i] = i & 8 ? 0.5f : -0.5f;
    row = 0;
    colour = which;
}

void smooth(unsigned times, float share)
{
    for (unsigned t = 0; t < times; t++)
        for (unsigned i = 0; i < BLOCK; i++) {
            held[t & 7] += (wave[i] - held[t & 7]) * share;
            wave[i] = held[t & 7];
        }
}

unsigned piece(void)
{
    if (row == SIDE) return 0;
    unsigned dot = row / ROWS == 4 ? colour : 0x07E0;
    for (unsigned i = 0; i < SIDE * ROWS; i++) pixels[i] = (unsigned short)(dot >> 8 | dot << 8);
    rect[0] = 0;
    rect[1] = (unsigned char)row;
    rect[2] = SIDE;
    rect[3] = ROWS;
    row += ROWS;
    return row < SIDE ? 3 : 1;
}

unsigned outside(void) { return *(volatile unsigned *)0x10; }
void endless(void) { for (;;) __asm__ volatile("nop"); }
