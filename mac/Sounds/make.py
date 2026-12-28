#!/usr/bin/env python3
"""Makes send.wav and receive.wav, the fwoop sounds, from nothing but arithmetic. Only needed after changing them.

Each has a breath of air, a note that slides, and a small bubble at the end. Sending goes up and arriving comes down.
Keep the pitch in clean tones and the air wide: noise squeezed into a narrow band gurgles like a bad recording."""
import math, pathlib, random, wave

RATE = 48000
D4, G4, E5, G5, A5 = 294.0, 392.0, 659.26, 783.99, 880.0

def count(seconds): return int(seconds * RATE)
def smooth(x): x = min(1, max(0, x)); return x * x * (3 - 2 * x)
def glide(a, b, x, curve=1.0): return a * (b / a) ** (min(1, max(0, x)) ** curve)   # Even steps in pitch.

class Filter:
    """A state variable filter, whose pitch can move while it runs."""
    def __init__(self): self.a = self.b = 0.0
    def __call__(self, x, freq, q, kind):
        g, k = math.tan(math.pi * min(freq, RATE * .45) / RATE), 1 / q
        high = (x - (g + k) * self.a - self.b) / (1 + g * (g + k))
        band = g * high + self.a; self.a = g * high + band
        low = g * band + self.b; self.b = g * band + low
        return low if kind == "low" else high

def bubble(start, end, seconds, curve=1.4, attack=.003, decay=.035, grow=0.0):
    """A note that slides while it rings. Its overtones fade sooner, as they do in real things. With grow it swells
    instead, like the "woo" in fwoop."""
    phase, out = 0.0, []
    for i in range(count(seconds)):
        t = i / RATE
        phase += 2 * math.pi * glide(start, end, t / (seconds * .75), curve) / RATE
        if grow: loud = smooth(t / .010) * (1 - grow + grow * smooth(t / (seconds * .7))) * smooth((seconds - t) / .016)
        else: loud = smooth(t / attack) * smooth((seconds - t) / .02)
        out.append(loud * sum(a * math.sin(m * phase) * (1 if grow else math.exp(-t * m ** .8 / decay)) for m, a in ((1, 1), (2, .10), (3, .03))))
    return out, out

def breeze(seconds, start, end, rise, seed):
    """Wide, bright air, different on each side."""
    sides = []
    for side in (0, 1):
        r, high, low, out = random.Random(seed * 10 + side), Filter(), Filter(), []
        for i in range(count(seconds)):
            t = i / RATE
            x = low(high(r.gauss(0, .4), 1400, .7, "high"), glide(start, end, t / seconds), .7, "low")
            out.append(x * smooth(t / rise) * smooth((seconds - t) / (seconds - rise)) ** 1.5)
        sides.append(out)
    return sides

def mix(*parts):
    """Each part is when it starts, how loud it is, and its two sides."""
    out = [[0.0] * max(count(at) + len(x[0]) for at, _, x in parts) for _ in (0, 1)]
    for at, volume, x in parts:
        for side in (0, 1):
            for i, v in enumerate(x[side], count(at)): out[side][i] += volume * v
    return out

def room(x, amount=.08, length=.07):
    """A small soft room: many tiny echoes, so none of them stands out."""
    sides = []
    for side in (0, 1):
        r, dry, low = random.Random(700 + side), x[side] + [0.0] * count(length), Filter()
        wet = [0.0] * len(dry)
        for k in range(70):
            t = .003 + (length - .005) * (k + r.random()) / 70
            echo = r.choice((-1, 1)) * math.exp(-t / (length * .33)) / 5
            for i, v in enumerate(x[side], count(t)): wet[i] += echo * v
        sides.append([a + amount * 5 * low(b, 7000, .7, "low") for a, b in zip(dry, wet)])
    return sides

def loudness(x):
    """How loud it seems, as broadcasters measure it (K-weighting), over its loudest 200 ms."""
    for b, a in (((1.53512485958697, -2.69169618940638, 1.19839281085285), (-1.69065929318241, .73248077421585)),
                 ((1.0, -2.0, 1.0), (-1.99004745483398, .99007225036621))):
        p = q = 0.0; out = []
        for v in x:
            y = b[0] * v + p; p = b[1] * v - a[0] * y + q; q = b[2] * v - a[1] * y; out.append(y)
        x = out
    size, best, total, power = count(.2), 1e-12, 0.0, [v * v for v in x]
    for i, v in enumerate(power):
        total += v - (power[i - size] if i >= size else 0); best = max(best, total / size)
    return -.691 + 10 * math.log10(best)

def finish(x):
    """The same loudness for both, room to spare, and clean silence at each end."""
    sides = []
    for s in x: f = Filter(); sides.append([f(v, 60, .7, "high") for v in s])
    gain = 10 ** ((-21 - loudness([(a + b) / 2 for a, b in zip(*sides)])) / 20)
    gain *= min(1, .7 / (max(max(map(abs, s)) for s in sides) * gain))
    end = min(len(sides[0]), max(i for i in range(len(sides[0])) if max(abs(s[i]) for s in sides) * gain > .0004) + count(.01))
    return [[v * gain * smooth(i / 12) * smooth((end - 1 - i) / count(.008)) for i, v in enumerate(s[:end])] for s in sides]

def save(name, x):
    data = b"".join(int(max(-1, min(1, v)) * 8388607).to_bytes(3, "little", signed=True) for pair in zip(*finish(room(x))) for v in pair)
    with wave.open(str(pathlib.Path(__file__).parent / name), "wb") as w:
        w.setnchannels(2); w.setsampwidth(3); w.setframerate(RATE); w.writeframes(data)

save("send.wav", mix((0, .55, breeze(.10, 2500, 9000, .035, 11)),
                     (0, .6, bubble(D4, E5, .10, 1.5, grow=.6)),
                     (.09, .5, bubble(G5, A5, .11, decay=.03, attack=.005))))
save("receive.wav", mix((0, .55, breeze(.10, 9000, 2200, .04, 12)),
                        (0, .6, bubble(G5, G4, .095, .9, grow=.3)),
                        (.088, .7, bubble(D4, G4, .12, attack=.005))))
