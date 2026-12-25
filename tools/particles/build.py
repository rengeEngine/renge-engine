"""Draws the pictures of assets/particles, which particles, Fire, Smoke,
Sparkles, Explosion and ForceField use. Needs Pillow:

    python3 tools/particles/build.py
"""
import random
from math import atan2, cos, exp, hypot, pi, sin, sqrt
from pathlib import Path

from PIL import Image

OUT = Path(__file__).resolve().parents[2] / "assets" / "particles"


def smooth(a, b, v):
    t = min(max((v - a) / (b - a), 0), 1)
    return t * t * (3 - 2 * t)


def bell(v, width):
    return exp(-((v / width) ** 2))


def noise(cells, seed, octaves=4):
    """Clouds: a function of x and y from -1 to 1, giving about 0 to 1."""
    rng = random.Random(seed)
    layers = []
    for o in range(octaves):
        c = cells * 2**o
        layers.append((c, 0.5**o, [[rng.random() for _ in range(c + 2)] for _ in range(c + 2)]))
    most = sum(w for _, w, _ in layers)

    def at(x, y):
        total = 0
        for c, w, g in layers:
            u, v = (x + 1) / 2 * c, (y + 1) / 2 * c
            i, j = int(u), int(v)
            s, t = smooth(0, 1, u - i), smooth(0, 1, v - j)
            top = g[j][i] * (1 - s) + g[j][i + 1] * s
            low = g[j + 1][i] * (1 - s) + g[j + 1][i + 1] * s
            total += (top * (1 - t) + low * t) * w
        return min(max((total / most - 0.5) * 1.8 + 0.5, 0), 1)

    return at


def save(name, n, paint):
    """paint(x, y, r) gives a color (a grey, or three numbers) and an alpha."""
    image = Image.new("RGBA", (n, n))
    pixels = []
    for j in range(n):
        for i in range(n):
            x, y = (i + 0.5) / n * 2 - 1, (j + 0.5) / n * 2 - 1
            r = hypot(x, y)
            color, alpha = paint(x, y, r)
            if not isinstance(color, tuple):
                color = (color,) * 3
            # (clear at the very edge, or the square would show)
            alpha *= 1 - smooth(0.88, 1, r)
            pixels.append(tuple(int(min(max(v, 0), 1) * 255 + 0.5) for v in (*color, alpha)))
    image.putdata(pixels)
    image.save(OUT / f"{name}.png", optimize=True)


def star(core, arm):
    def paint(x, y, r):
        u, v = abs(x + y) / sqrt(2), abs(x - y) / sqrt(2)
        ray = lambda across, along, reach: exp(-across / arm) * max(1 - along * reach, 0) ** 1.5
        long = max(ray(abs(x), abs(y), 1), ray(abs(y), abs(x), 1))
        short = max(ray(u, v, 1.7), ray(v, u, 1.7))
        # (laid over each other rather than added up, which makes a square of the middle)
        rest = (1 - bell(r, core)) * (1 - 0.8 * long) * (1 - 0.45 * short) * (1 - 0.2 * max(1 - r, 0) ** 2)
        return 1, 1 - rest

    return paint


def puff(seed, cells, soft, ragged=0.7):
    """A ragged round cloud: how thick it is."""
    rough = noise(cells, seed)
    return lambda x, y, r: 1 - smooth(0.62 - soft, 0.92, r + (rough(x, y) - 0.5) * ragged)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    save("sparkles_main", 128, star(0.14, 0.03))
    save("sparkle", 64, star(0.16, 0.045))

    # Fire multiplies these greys by four times its color.
    thick, rough = puff(5, 3, 0.35, 0.45), noise(5, 6)

    def flame(x, y, r):
        t = thick(x, y, r)
        return 0.1 + 0.42 * t * (0.55 + 0.45 * rough(x, y)), t**1.4 * 0.8

    save("fire_main", 128, flame)

    rng = random.Random(8)
    dots = []
    for _ in range(9):
        away, turn = rng.uniform(0.1, 0.75), rng.uniform(0, 2 * pi)
        dots.append((away * cos(turn), away * sin(turn), rng.uniform(0.05, 0.1)))

    def sparks(x, y, r):
        v = sum(bell(hypot(x - a, y - b), s) for a, b, s in dots)
        return v, v

    save("fire_sparks_main", 128, sparks)

    cloud, light, holes = puff(21, 3, 0.6), noise(4, 22), noise(4, 23)
    save("smoke_main", 256, lambda x, y, r: (0.72 + 0.28 * light(x, y), cloud(x, y, r) * (0.55 + 0.45 * holes(x, y))))

    ball, hot = puff(31, 4, 0.5), noise(5, 32)

    def fireball(x, y, r):
        t = ball(x, y, r)
        h = t * (0.35 + 0.75 * hot(x, y))
        return tuple(a * (1 - h) + b * h for a, b in ((0.5, 1.25), (0.12, 0.95), (0.03, 0.5))), t

    save("explosion01_core_main", 256, fireball)

    def shockwave(x, y, r):
        v = bell(r - 0.78, 0.05) + (0.35 * smooth(0.3, 0.78, r) if r < 0.78 else 0)
        return min(v, 1) * 0.5, min(v, 1) * 0.6

    save("explosion01_shockwave_main", 256, shockwave)

    streaks = noise(9, 41, 2)

    def flash(x, y, r):
        ray = streaks(x / max(r, 0.01) * 0.95, y / max(r, 0.01) * 0.95)
        v = min(bell(r, 0.3) + max(1 - r, 0) ** 2 * (0.2 + 0.9 * ray), 1)
        return v * 0.8, v

    save("explosion01_implosion_main", 256, flash)

    def vortex(x, y, r):
        arm, band = 0.5 + 0.5 * cos(3 * atan2(y, x) + 7 * r), bell(r - 0.6, 0.22)
        return 0.2 * arm * band, 0.45 * arm**2 * band

    save("forcefield_vortex_main", 128, vortex)
    # (thirty of these lie on top of each other)
    save("forcefield_glow_main", 128, lambda x, y, r: ((0.35, 0.6, 1), 0.012 * (1 - r) + 0.05 * bell(r - 0.78, 0.1)))


if __name__ == "__main__":
    main()
