import os, pathlib, re, subprocess, sys, time, concurrent.futures as cf, tempfile, shutil
tool, package, setup, seed, check, minutes = sys.argv[1:7]
begin = time.time(); limit = 60 * float(minutes)
here = pathlib.Path(tempfile.mkdtemp())

def play(args, folder):
    folder.mkdir(parents=True, exist_ok=True)
    r = subprocess.run([tool, package, "random", "--setup", setup, "--map", os.environ["MAP"], "--out", str(folder), *args], capture_output=True, text=True, env={**os.environ, "SMK37_ONLY": check})
    return r.stdout, r.stderr

def read(path):
    out = []
    for l in path.read_text().splitlines():
        w = l.split(); out.append((int(w[0]), w[1:]))
    return out

def gestures(steps):
    out, open_, vel = [], {}, None
    for at, w in steps:
        if w[0] == "velocity": vel = (at, w); continue
        name = (w[0], w[1]) if len(w) > 2 else (w[0], "")
        lets = w[0] in ("key", "button") or (w[0] == "analog" and (int(w[1]) < 16 or int(w[1]) >= 20))
        item = ([vel] if vel and w[0] == "key" else []) + [(at, w)]
        vel = None
        if name in open_:
            out[open_[name]].extend(item)
            if lets and w[2] == "0": del open_[name]
        else:
            open_[name] = len(out); out.append(list(item))
            if lets and w[2] == "0": del open_[name]
    return out

def flat(some): return sorted((s for g in some for s in g), key=lambda s: s[0])
count = 0
def fails(some, only=None):
    global count
    count += 1
    f = here / f"t{count}"; f.mkdir()
    p = f / "given.steps"; p.write_text("".join(f"{at} {' '.join(w)}\n" for at, w in flat(some)))
    out, err = play(["--steps", str(p)], f / "out")
    bad = f"FAIL {check} " in out
    return bad, f, out, err

out, err = play(["--seed", seed, "--seconds", os.environ.get("SECONDS_A_PLAY", "60")], here / "seed")
print(out[:1500], err[-6000:], flush=True)
found = list((here / "seed").glob(f"random-{check}-{seed}*.steps"))
if not found: sys.exit("not found again from its seed")
kept = gestures(read(found[0]))
print("gestures", len(kept), "after", round(time.time() - begin), "s", flush=True)
bad, f, out, err = fails(kept)
print("from its steps:", bad, round(time.time() - begin), "s", flush=True)
if not bad: sys.exit("its steps do not show it")
parts = 4
pool = cf.ThreadPoolExecutor(4)
last = (f, out, err)
while len(kept) > 1 and time.time() - begin < limit:
    size = -(-len(kept) // parts)
    tries = [kept[:a] + kept[a + size:] for a in range(0, len(kept), size)]
    hit = None
    for k in range(0, len(tries), 4):
        if time.time() - begin > limit: break
        for some, (bad, *rest) in zip(tries[k:k + 4], pool.map(fails, tries[k:k + 4])):
            if bad and hit is None: hit, last = some, rest
        if hit: break
    print(f"{len(kept)} in {parts} parts -> {len(hit) if hit else 'no less'}  {round(time.time() - begin)} s", flush=True)
    if hit: kept = hit; parts = max(parts - 1, 2)
    elif size == 1: break
    else: parts = min(parts * 2, len(kept))
print("LEAST", len(kept))
for at, w in flat(kept): print(at, *w)
print(last[1][:900]); print(last[2][-6000:])
import wave, struct, numpy as np
for w in last[0].rglob("*.wav"):
    with wave.open(str(w)) as x:
        n, ch, rate = x.getnframes(), x.getnchannels(), x.getframerate()
        a = np.frombuffer(x.readframes(n), np.int16).reshape(-1, ch).astype(float)
    print(w.name, n, rate, "mean", a.mean(0), "peak", abs(a).max(0))
    for c in range(ch):
        z = a[:, c] - a[:, c].mean(); s = abs(np.fft.rfft(z * np.hanning(len(z)))); hz = np.fft.rfftfreq(len(z), 1 / rate)
        top = np.argsort(-s)[:12]; print(" ch", c, [(round(hz[t], 1), int(s[t])) for t in top])
        e = [int(abs(z[i:i + rate // 20]).max()) for i in range(0, len(z), rate // 20)]; print("   each 50 ms:", e[:60])
