#!/usr/bin/env python3
"""Builds assets/character from Quaternius' Universal Animation Library 1 and 2.

    python3 tools/character/build.py AnimationLibrary_Godot_Standard.glb UAL2_Standard.glb assets/character

Both packs are CC0 and hold the same mannequin on the same skeleton (see
assets/character/SOURCE.txt). This writes that mannequin as a skinned mesh
and every clip as the turns of its bones, in studs and facing -Z:

    body.mesh.gz        a "version 4.00" mesh
    animations.bin.gz   the skeleton and the clips (renge-core's character.rs reads it)

Needs nothing but Python.
"""
import gzip
import json
import math
import struct
import sys

STUDS = 2.8  # studs in a metre: a 5.1 stud tall player
FPS = 30
TURN_ERROR = math.radians(0.6)
MOVE_ERROR = 0.006
MOVE_RANGE = 8.0  # studs an i16 spans either way
MAIN, JOINTS = (255, 255, 255, 255), (72, 74, 82, 255)

# (clip in the pack, its name here, whether it repeats)
CLIPS = [
    [
        ("Idle_Loop", "idle", 1), ("Idle_Talking_Loop", "idle-talking", 1), ("Idle_Torch_Loop", "idle-torch", 1),
        ("Walk_Loop", "walk", 1), ("Walk_Formal_Loop", "walk-formal", 1), ("Jog_Fwd_Loop", "jog", 1),
        ("Sprint_Loop", "sprint", 1), ("Crouch_Idle_Loop", "crouch-idle", 1), ("Crouch_Fwd_Loop", "crouch-walk", 1),
        ("Jump_Start", "jump-start", 0), ("Jump_Loop", "jump-loop", 1), ("Jump_Land", "jump-land", 0),
        ("Roll", "roll", 0), ("Swim_Fwd_Loop", "swim", 1), ("Swim_Idle_Loop", "swim-idle", 1),
        ("Sitting_Enter", "sit-down", 0), ("Sitting_Idle_Loop", "sit", 1), ("Sitting_Talking_Loop", "sit-talking", 1),
        ("Sitting_Exit", "stand-up", 0), ("Driving_Loop", "drive", 1), ("Dance_Loop", "dance", 1),
        ("Death01", "death", 0), ("Hit_Chest", "hit-chest", 0), ("Hit_Head", "hit-head", 0),
        ("Interact", "interact", 0), ("PickUp_Table", "pick-up", 0), ("Push_Loop", "push", 1),
        ("Fixing_Kneeling", "fix-kneeling", 0), ("Punch_Enter", "punch-ready", 0), ("Punch_Jab", "punch-jab", 0),
        ("Punch_Cross", "punch-cross", 0), ("Sword_Idle", "sword-idle", 1), ("Sword_Attack", "sword-attack", 0),
        ("Pistol_Idle_Loop", "pistol-idle", 1), ("Pistol_Aim_Down", "pistol-aim-down", 1),
        ("Pistol_Aim_Neutral", "pistol-aim", 1), ("Pistol_Aim_Up", "pistol-aim-up", 1),
        ("Pistol_Shoot", "pistol-shoot", 0), ("Pistol_Reload", "pistol-reload", 0),
        ("Spell_Simple_Enter", "spell-start", 0), ("Spell_Simple_Idle_Loop", "spell-idle", 1),
        ("Spell_Simple_Shoot", "spell-cast", 0), ("Spell_Simple_Exit", "spell-end", 0),
    ],
    [
        ("Idle_FoldArms_Loop", "idle-arms-folded", 1), ("Idle_Lantern_Loop", "idle-lantern", 1),
        ("Idle_No_Loop", "shake-head", 1), ("Yes", "nod", 0), ("Idle_Rail_Loop", "lean-on-rail", 1),
        ("Idle_Rail_Call", "call-from-rail", 0), ("Idle_TalkingPhone_Loop", "talk-on-phone", 1),
        ("Idle_Shield_Loop", "shield-idle", 1), ("Idle_Shield_Break", "shield-break", 0),
        ("Shield_OneShot", "shield-bash", 0), ("Shield_Dash_RM", "shield-dash", 0), ("Walk_Carry_Loop", "walk-carrying", 1),
        ("NinjaJump_Start", "ninja-jump-start", 0), ("NinjaJump_Idle_Loop", "ninja-jump-loop", 1),
        ("NinjaJump_Land", "ninja-jump-land", 0), ("Slide_Start", "slide-start", 0), ("Slide_Loop", "slide-loop", 1),
        ("Slide_Exit", "slide-end", 0), ("ClimbUp_1m_RM", "climb-ledge", 0), ("Hit_Knockback", "knockback", 0),
        ("LayToIdle", "get-up", 0), ("Chest_Open", "open-chest", 0), ("Consume", "consume", 0),
        ("Farm_Harvest", "harvest", 0), ("Farm_PlantSeed", "plant-seed", 0), ("Farm_Watering", "water-plants", 0),
        ("TreeChopping_Loop", "chop-tree", 1), ("OverhandThrow", "throw", 0), ("Melee_Hook", "punch-hook", 0),
        ("Melee_Hook_Rec", "punch-hook-recover", 0), ("Sword_Block", "sword-block", 0), ("Sword_Dash_RM", "sword-dash", 0),
        ("Sword_Regular_A", "sword-slash-1", 0), ("Sword_Regular_A_Rec", "sword-slash-1-recover", 0),
        ("Sword_Regular_B", "sword-slash-2", 0), ("Sword_Regular_B_Rec", "sword-slash-2-recover", 0),
        ("Sword_Regular_C", "sword-slash-3", 0), ("Sword_Regular_Combo", "sword-combo", 0),
        ("Zombie_Idle_Loop", "zombie-idle", 1), ("Zombie_Walk_Fwd_Loop", "zombie-walk", 1),
        ("Zombie_Scratch", "zombie-scratch", 0),
    ],
]

ON_FOOT = ("walk", "walk-formal", "walk-carrying", "jog", "sprint", "crouch-walk", "zombie-walk")

# The engine lays a swimmer down itself, head first the way it goes: these
# clips, which lie down already, are stood up.
LYING = ("swim",)


# ---- quaternions (x, y, z, w) and vectors

def qmul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (aw * bx + ax * bw + ay * bz - az * by, aw * by - ax * bz + ay * bw + az * bx,
            aw * bz + ax * by - ay * bx + az * bw, aw * bw - ax * bx - ay * by - az * bz)


def qinv(q):
    return (-q[0], -q[1], -q[2], q[3])


def qnorm(q):
    n = math.sqrt(sum(c * c for c in q))
    return tuple(c / n for c in q)


def turn(q, v):
    x, y, z, _ = qmul(qmul(q, (*v, 0.0)), qinv(q))
    return (x, y, z)


def add(a, b):
    return tuple(p + q for p, q in zip(a, b))


def sub(a, b):
    return tuple(p - q for p, q in zip(a, b))


def scaled(v, k):
    return tuple(c * k for c in v)


def unit(v):
    n = math.sqrt(sum(c * c for c in v))
    return tuple(c / n for c in v)


def mix(a, b, t):
    return tuple(p + (q - p) * t for p, q in zip(a, b))


def nlerp(a, b, t):
    if sum(p * q for p, q in zip(a, b)) < 0:
        b = tuple(-c for c in b)
    return qnorm(mix(a, b, t))


def apart(a, b):
    return 2 * math.acos(min(1.0, abs(sum(p * q for p, q in zip(a, b)))))


def arc(a, b):
    """The shortest turn that points a along b."""
    a, b = unit(a), unit(b)
    d = sum(p * q for p, q in zip(a, b))
    if d < -0.9999:
        return (0.0, 1.0, 0.0, 0.0)
    c = (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])
    return qnorm((*c, 1 + d))


def rows(q):
    x, y, z, w = q
    return (1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w),
            2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w),
            2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y))


# ---- glTF

class Glb:
    def __init__(self, path):
        with open(path, "rb") as f:
            data = f.read()
        n = struct.unpack("<I", data[12:16])[0]
        self.json, self.bin = json.loads(data[20:20 + n]), data[28 + n:]
        self.nodes = self.json["nodes"]
        self.parent = {c: i for i, node in enumerate(self.nodes) for c in node.get("children", [])}

    def read(self, index):
        a = self.json["accessors"][index]
        view = self.json["bufferViews"][a["bufferView"]]
        count = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
        code, size = {5126: ("f", 4), 5123: ("H", 2), 5121: ("B", 1), 5125: ("I", 4)}[a["componentType"]]
        step = view.get("byteStride", count * size)
        at = view.get("byteOffset", 0) + a.get("byteOffset", 0)
        return [struct.unpack_from("<%d%s" % (count, code), self.bin, at + k * step) for k in range(a["count"])]

    def tree(self, node, above=None, out=None):
        """The bones from `node` down, without the tips that move nothing: (node, parent's place in the list)."""
        out = [] if out is None else out
        if "leaf" in self.nodes[node]["name"]:
            return out
        out.append((node, above))
        here = len(out) - 1
        for c in self.nodes[node].get("children", []):
            self.tree(c, here, out)
        return out


def main():
    first, second, folder = Glb(sys.argv[1]), Glb(sys.argv[2]), sys.argv[3]
    root = next(i for i, n in enumerate(second.nodes) if n["name"] == "root")
    bones = second.tree(root)
    names = [second.nodes[b]["name"] for b, _ in bones]
    names[names.index("Head")] = "head"
    above = [p for _, p in bones]
    # (facing -Z: everything hangs from a root turned half way round)
    about = (0.0, 1.0, 0.0, 0.0)
    rest_turn = [qnorm(second.nodes[b].get("rotation", (0, 0, 0, 1))) for b, _ in bones]
    rest_at = [scaled(second.nodes[b].get("translation", (0, 0, 0)), STUDS) for b, _ in bones]
    raw_rest = list(rest_turn)
    rest_turn[0] = qmul(about, rest_turn[0])
    rest_at[0] = turn(about, rest_at[0])
    world_turn, world_at = [], []
    for i, p in enumerate(above):
        if p is None:
            world_turn.append(rest_turn[i])
            world_at.append(rest_at[i])
        else:
            world_turn.append(qnorm(qmul(world_turn[p], rest_turn[i])))
            world_at.append(add(world_at[p], turn(world_turn[p], rest_at[i])))

    mesh(second, bones, names, above, world_turn, world_at, folder + "/body.mesh.gz")

    # Each clip: per bone the turn since rest, per frame; and how the hips move.
    clips = []
    for pack, wanted in ((first, CLIPS[0]), (second, CLIPS[1])):
        start = next(i for i, n in enumerate(pack.nodes) if n["name"] == "root")
        same = {node: i for i, (node, _) in enumerate(pack.tree(start))}
        assert len(same) == len(names)
        found = {a["name"]: a for a in pack.json["animations"]}
        for source, name, loops in wanted:
            clips.append(clip(pack, found[source], same, raw_rest, name, loops))
    by_name = {c["name"]: c for c in clips}
    fk = (names, above, rest_turn, rest_at, world_turn, world_at)
    clips += made(by_name, fk)
    for c in clips:
        if c["name"] in LYING:
            stand(c, fk)
        c["speed"] = ground_speed(c, fk) if c["name"] in ON_FOOT else 0.0
        reduce(c)
        print("%-24s %4.2f s  %3d keys  %5.2f studs/s" % (c["name"], (c["frames"] - 1) / FPS, len(c["keys"]), c["speed"]))
    write(clips, names, above, rest_turn, rest_at, folder + "/animations.bin.gz")


def clip(pack, source, same, rest, name, loops):
    frames = max(len(pack.read(s["input"])) for s in source["samplers"])
    turns = [[(0.0, 0.0, 0.0, 1.0)] * frames for _ in rest]
    moves = {}
    for channel in source["channels"]:
        bone = same.get(channel["target"]["node"])
        path = channel["target"]["path"]
        if bone is None or path == "scale":
            continue
        sampler = source["samplers"][channel["sampler"]]
        times = [t[0] for t in pack.read(sampler["input"])]
        values = pack.read(sampler["output"])
        begin = times[0]
        out = []
        for f in range(frames):
            t = begin + f / FPS
            k = next((i for i in range(len(times) - 1) if times[i + 1] >= t - 1e-4), len(times) - 1)
            if k == len(times) - 1:
                out.append(values[-1])
            else:
                u = min(1.0, max(0.0, (t - times[k]) / (times[k + 1] - times[k])))
                out.append(nlerp(values[k], values[k + 1], u) if path == "rotation" else mix(values[k], values[k + 1], u))
        if path == "rotation":
            turns[bone] = [qnorm(qmul(qinv(rest[bone]), qnorm(q))) for q in out]
        elif bone == 1:
            # (the hips; the root's own travel is left to whoever moves the character)
            at = pack.nodes[channel["target"]["node"]].get("translation", (0, 0, 0))
            moves[bone] = [turn(qinv(rest[bone]), scaled(sub(v, at), STUDS)) for v in out]
    return {"name": name, "loops": loops, "frames": frames, "turns": dict(enumerate(turns)), "moves": moves}


def pose(c, frame, fk):
    """Where every bone is in a frame: (turns, places)."""
    names, above, rest_turn, rest_at, _, _ = fk
    turns, places = [], []
    for i, p in enumerate(above):
        t = c["turns"].get(i)
        q = qmul(rest_turn[i], t[frame] if t else (0, 0, 0, 1))
        at = rest_at[i]
        if i in c["moves"]:
            at = add(at, turn(rest_turn[i], c["moves"][i][frame]))
        if p is not None:
            at = add(places[p], turn(turns[p], at))
            q = qmul(turns[p], q)
        turns.append(qnorm(q))
        places.append(at)
    return turns, places


def stand(c, fk):
    """Turns a clip that lies face down upright, its hips where they rest."""
    up = (0.5 ** 0.5, 0.0, 0.0, 0.5 ** 0.5)
    _, _, rest_turn, _, _, rest_place = fk
    seen = [pose(c, f, fk) for f in range(c["frames"])]
    mean = scaled([sum(places[1][k] for _, places in seen) for k in range(3)], 1.0 / len(seen))
    hips, moves = [], []
    for turns, places in seen:
        base = qmul(turns[0], rest_turn[1])
        hips.append(qnorm(qmul(qinv(base), qmul(up, turns[1]))))
        moves.append(turn(qinv(base), turn(up, sub(places[1], mean))))
    c["turns"][1], c["moves"][1] = hips, moves


def ground_speed(c, fk):
    """How fast the ground passes under the planted feet, in studs a second."""
    names = fk[0]
    feet = [names.index("ball_l"), names.index("ball_r")]
    at = [pose(c, f, fk)[1] for f in range(c["frames"])]
    low = min(p[b][1] for p in at for b in feet)
    seen = []
    for f in range(c["frames"] - 1):
        for b in feet:
            if at[f][b][1] < low + 0.12 and at[f + 1][b][1] < low + 0.12:
                seen.append((at[f + 1][b][2] - at[f][b][2]) * FPS)
    seen.sort()
    speed = seen[len(seen) // 2] if seen else 0.0
    return speed if speed > 1.0 else 0.0


def made(by_name, fk):
    """Clips the packs don't have."""
    names, above, rest_turn, rest_at, world_turn, world_at = fk
    at = {n: i for i, n in enumerate(names)}
    kids = {i: [k for k, p in enumerate(above) if p == i] for i in range(len(names))}

    def under(i):
        return [i] + [d for k in kids[i] for d in under(k)]

    def fingers(side):
        return [i for i in under(at["hand_" + side]) if i != at["hand_" + side]]

    grip = {i: by_name["sword-idle"]["turns"][i][0] for i in fingers("r")}
    # (the left hand's grip is the right one's mirrored, on a mirrored skeleton)
    for i in fingers("l"):
        x, y, z, w = grip[at[names[i][:-1] + "r"]]
        grip[i] = (x, -y, -z, w)

    def aim(directions, still):
        """Turns that point bones (by name) along directions; `still` bones keep their world turn from rest."""
        world, out = {}, {}
        for i, p in enumerate(above):
            base = world[p] if p is not None else (0, 0, 0, 1)
            if names[i] in directions:
                tip = kids[i][0]
                now = turn(world_turn[i], rest_at[tip])
                world[i] = qmul(arc(now, directions[names[i]]), world_turn[i])
            elif names[i] in still:
                world[i] = world_turn[i]
            else:
                world[i] = qmul(base, rest_turn[i])
            world[i] = qnorm(world[i])
            out[i] = qnorm(qmul(qinv(rest_turn[i]), qmul(qinv(base), world[i])))
        return out

    # Up a ladder, hand over hand. (-Z is ahead, and the right side is +X.)
    frames, turns, moves = 31, {i: [] for i in range(len(names))}, []
    for f in range(frames):
        phase = f / (frames - 1) * math.tau
        directions = {"spine_01": (0, 1, -0.08), "spine_02": (0, 1, -0.05)}
        for side, x, high in (("l", -1, 0.5 + 0.5 * math.cos(phase)), ("r", 1, 0.5 - 0.5 * math.cos(phase))):
            low = 1 - high
            directions["upperarm_" + side] = mix((x * 0.35, -0.25, -0.9), (x * 0.2, 0.75, -0.6), high)
            directions["lowerarm_" + side] = mix((-x * 0.1, 0.75, -0.6), (-x * 0.05, 0.95, -0.35), high)
            directions["hand_" + side] = (0, 0.95, -0.3)
            directions["thigh_" + side] = mix((x * 0.12, -0.95, -0.3), (x * 0.25, -0.35, -0.9), low)
            directions["calf_" + side] = mix((0, -0.97, 0.15), (0, -0.85, 0.5), low)
        now = aim(directions, ("foot_l", "foot_r"))
        now.update(grip)
        for i, q in now.items():
            turns[i].append(q)
        moves.append(turn(qinv(raw_world(fk, 1)), (0, 0.10 * math.cos(2 * phase), -0.15)))
    climb = {"name": "climb", "loops": 1, "frames": frames, "turns": turns, "moves": {1: moves}}

    # The right arm out in front, to hold something.
    held = aim({"clavicle_r": (1, 0.02, -0.1), "upperarm_r": (0.25, -0.93, -0.3), "lowerarm_r": (-0.05, 0.0, -1),
                "hand_r": (-0.02, 0.0, -1)}, ())
    held.update(grip)
    arm = under(at["clavicle_r"])
    hold = {"name": "hold-tool", "loops": 1, "frames": 2, "turns": {i: [held[i]] * 2 for i in arm}, "moves": {}}

    # What a tool does over whatever the legs are doing: from the waist up.
    chest = under(at["spine_01"])

    def upper(source, name):
        c = by_name[source]
        return {"name": name, "loops": 0, "frames": c["frames"], "turns": {i: c["turns"][i] for i in chest}, "moves": {}}

    return [climb, hold, upper("sword-slash-1", "tool-slash"), upper("punch-cross", "tool-lunge"),
            upper("throw", "tool-throw"), upper("pistol-aim", "tool-aim"), upper("pistol-shoot", "tool-shoot"),
            upper("pistol-reload", "tool-reload")]


def raw_world(fk, bone):
    return fk[4][bone]


def reduce(c):
    """Keeps the frames that the ones around them don't already say."""
    n = c["frames"]
    tracks = [(t, apart, nlerp, TURN_ERROR) for t in c["turns"].values()]
    tracks += [(m, math.dist, mix, MOVE_ERROR) for m in c["moves"].values()]
    # (channels that keep still say nothing about which frames matter)
    tracks = [t for t in tracks if any(t[1](t[0][0], v) > t[3] * 0.5 for v in t[0])]
    keep, last = [0], 0
    while last < n - 1:
        end = last + 1
        while end + 1 < n and end + 1 - last <= 15:
            to = end + 1
            if all(far(v[f], between(v[last], v[to], (f - last) / (to - last))) <= limit
                   for v, far, between, limit in tracks for f in range(last + 1, to)):
                end = to
            else:
                break
        keep.append(end)
        last = end
    c["keys"] = keep


def text(s):
    return struct.pack("<B", len(s)) + s.encode()


def column(values):
    """i16s as their differences, low bytes then high ones: easy to press."""
    low, high, last = bytearray(), bytearray(), 0
    for v in values:
        d = (v - last) & 0xFFFF
        last = v
        low.append(d & 255)
        high.append(d >> 8)
    return bytes(low + high)


def write(clips, names, above, rest_turn, rest_at, path):
    out = bytearray(b"RNGA\x01")
    out += struct.pack("<H", len(names))
    for n, p, q, at in zip(names, above, rest_turn, rest_at):
        out += text(n) + struct.pack("<h7f", -1 if p is None else p, *at, *q)
    out += struct.pack("<H", len(clips))
    for c in sorted(clips, key=lambda c: c["name"]):
        keys = c["keys"]
        out += text(c["name"]) + struct.pack("<BfHH", c["loops"], c["speed"], FPS, len(keys))
        out += column(keys)
        channels = [(i, 0, t) for i, t in sorted(c["turns"].items())] + [(i, 1, m) for i, m in c["moves"].items()]
        out += struct.pack("<H", len(channels))
        for bone, kind, values in channels:
            values = [values[k] for k in keys]
            if kind == 0:
                kept = [values[0]]
                for q in values[1:]:
                    kept.append(q if sum(a * b for a, b in zip(q, kept[-1])) >= 0 else tuple(-v for v in q))
                values = [tuple(round(v * 32767) for v in q) for q in kept]
            else:
                values = [tuple(round(max(-1, min(1, v / MOVE_RANGE)) * 32767) for v in m) for m in values]
            still = all(v == values[0] for v in values)
            out += struct.pack("<HBB", bone, kind, still)
            for part in zip(*(values[:1] if still else values)):
                out += column(part)
    pressed = gzip.compress(bytes(out), 9, mtime=0)
    with open(path, "wb") as f:
        f.write(pressed)
    print("%d clips, %d bytes, %d pressed" % (len(clips), len(out), len(pressed)))


def mesh(pack, bones, names, above, world_turn, world_at, path):
    skin = pack.json["skins"][0]
    place = {node: i for i, (node, _) in enumerate(bones)}
    joint = []
    for node in skin["joints"]:
        while node not in place:  # (a tip: its bone)
            node = pack.parent[node]
        joint.append(place[node])
    # The skin has to be made for the skeleton at rest.
    for node, m in zip(skin["joints"], pack.read(skin["inverseBindMatrices"])):
        if node in place:
            at = scaled(turn((0, 1, 0, 0), world_at[place[node]]), 1 / STUDS)
            zero = [m[0 + k] * at[0] + m[4 + k] * at[1] + m[8 + k] * at[2] + m[12 + k] for k in range(3)]
            assert max(map(abs, zero)) < 2e-3, (names[place[node]], zero)
    triangles = []
    for primitive, color in zip(pack.json["meshes"][0]["primitives"], (MAIN, JOINTS)):
        a = primitive["attributes"]
        places, normals = pack.read(a["POSITION"]), pack.read(a["NORMAL"])
        ids, weights = pack.read(a["JOINTS_0"]), pack.read(a["WEIGHTS_0"])
        most = 1 if isinstance(weights[0][0], float) else 255
        corners = []
        for p, n, i, w in zip(places, normals, ids, weights):
            by_bone = {}
            for b, v in zip(i, w):
                if v > 0:
                    by_bone[joint[b]] = by_bone.get(joint[b], 0) + v / most
            total = sum(by_bone.values())
            whole = sorted(((round(v / total * 255), b) for b, v in by_bone.items()), reverse=True)
            whole[0] = (whole[0][0] + 255 - sum(v for v, _ in whole), whole[0][1])
            corners.append((scaled((-p[0], p[1], -p[2]), STUDS), (-n[0], n[1], -n[2]), tuple((b, v) for v, b in whole if v), color))
        index = [i[0] for i in pack.read(primitive["indices"])]
        triangles += [tuple(corners[i] for i in index[k:k + 3]) for k in range(0, len(index), 3)]
    # In groups that use 26 bones at most, alike ones together.
    order = sorted(triangles, key=lambda t: min(b for c in t for b, _ in c[2]))
    subsets, verts, faces = [], [], []
    current = None
    for t in order:
        needed = {b for c in t for b, _ in c[2]}
        if current is None or len(current["bones"].keys() | needed) > 26:
            current = {"face": len(faces), "vert": len(verts), "bones": {}, "seen": {}}
            subsets.append(current)
        for b in sorted(needed):
            current["bones"].setdefault(b, len(current["bones"]))
        face = []
        for c in t:
            if c not in current["seen"]:
                current["seen"][c] = len(verts)
                verts.append((c, [(current["bones"][b], v) for b, v in c[2]]))
            face.append(current["seen"][c])
        faces.append(face)
        current["faces"], current["verts"] = len(faces) - current["face"], len(verts) - current["vert"]
    text_bytes, offsets = bytearray(), []
    for n in names:
        offsets.append(len(text_bytes))
        text_bytes += n.encode() + b"\0"
    out = bytearray(b"version 4.00\n")
    out += struct.pack("<HHIIHHIHBB", 24, 0, len(verts), len(faces), 2, len(names), len(text_bytes), len(subsets), 0, 0)
    for (p, n, _, color), _ in verts:
        out += struct.pack("<8f", *p, *n, 0, 0) + bytes((127, 127, 254, 254)) + bytes(color)
    for _, pull in verts:
        pull = (pull + [(0, 0)] * 4)[:4]
        out += bytes(b for b, _ in pull) + bytes(v for _, v in pull)
    for f in faces:
        out += struct.pack("<3I", *f)
    out += struct.pack("<2I", 0, len(faces))
    for i, p in enumerate(above):
        out += struct.pack("<IHHf", offsets[i], 0xFFFF if p is None else p, 0xFFFF, 1.0)
        out += struct.pack("<12f", *rows(world_turn[i]), *world_at[i])
    out += text_bytes
    for s in subsets:
        table = sorted(s["bones"], key=s["bones"].get)
        out += struct.pack("<5I", s["face"], s["faces"], s["vert"], s["verts"], len(table))
        out += struct.pack("<26H", *(table + [0xFFFF] * (26 - len(table))))
    pressed = gzip.compress(bytes(out), 9, mtime=0)
    with open(path, "wb") as f:
        f.write(pressed)
    print("mesh: %d corners, %d triangles, %d groups, %d bytes pressed" % (len(verts), len(faces), len(subsets), len(pressed)))


main()
