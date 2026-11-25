"""Builds the Tesela logo through VectorCraft's command API.

The mark: three tiles, the way the app splits space. The biggest one in
the app's amber, the other two in bone, one of them dimmer. Flat colours,
nothing else, so it reads the same at 1024 px and at 16 px.

    python3 generar-logo.py <output folder>
"""
import json, subprocess, sys, os

CLI = os.path.expanduser("~/Downloads/vectorcraft-cli-0.24.1-macos-universal/vectorcraft-cli")
OUT = sys.argv[1]
WORK = os.path.dirname(os.path.abspath(__file__))

AMBER = "#E8A83E"
BONE = "#ECE6DA"
GRAPHITE = "#262523"


class Doc:
    def __init__(self, w, h):
        self.steps = []
        self.add("file.new", width=w, height=h, units="Pixels", backgroundContents="transparent")

    def add(self, cmd, **params):
        self.steps.append({"command": cmd, "params": params})
        return f"${len(self.steps) - 1}.id"

    def rect(self, x, y, w, h, radius, color, opacity=None):
        r = self.add("shape.rectangle", x=x, y=y, width=w, height=h, radius=radius)
        self.add("paint.setFill", ids=[r], color=color)
        self.add("paint.setStroke", ids=[r], none=True)
        if opacity is not None:
            self.add("transparency.set", ids=[r], opacity=opacity)
        return r

    def run(self, name, exports):
        path = os.path.join(WORK, name + ".json")
        json.dump(self.steps, open(path, "w"), indent=1)
        args = [CLI, "run", "--commands", path]
        for e in exports:
            args += ["--export", e]
        res = subprocess.run(args, capture_output=True, text=True)
        os.remove(path)
        bad = [l for l in res.stdout.splitlines() if '"error"' in l]
        if res.returncode != 0 or bad:
            print(res.stdout[-3000:], res.stderr[-3000:])
            sys.exit(1)


def tiles(d, x, y, s, second=BONE):
    """The mark in a square of side `s`: a big tile on the left, the right
    column cut in two (the bigger part on top, as the app lays it out)."""
    gap = s * 0.07
    rad = s * 0.09
    left = (s - gap) * 0.58
    right = s - gap - left
    top = (s - gap) * 0.6
    d.rect(x, y, left, s, rad, AMBER)
    d.rect(x + left + gap, y, right, top, rad, second)
    d.rect(x + left + gap, y + top + gap, right, s - gap - top, rad, second, opacity=45)


def app_icon():
    d = Doc(1024, 1024)
    bg = d.rect(100, 100, 824, 824, 186, GRAPHITE)
    d.add("effect.apply", ids=[bg], effect="stylize.dropShadow",
          params={"opacity": 40, "x": 0, "y": 12, "blur": 22, "color": "#000000"})
    tiles(d, 262, 262, 500)
    d.add("document.save", path=os.path.join(OUT, "icono.vectorcraft"))
    d.run("icono", [os.path.join(OUT, "icono.svg"), os.path.join(OUT, "icono-1024.png")])


def mark():
    d = Doc(512, 512)
    tiles(d, 16, 16, 480)
    d.add("document.save", path=os.path.join(OUT, "marca.vectorcraft"))
    d.run("marca", [os.path.join(OUT, "marca.svg"), os.path.join(OUT, "marca-512.png")])


def lockup(dark):
    w, h = 1400, 400
    d = Doc(w, h)
    d.rect(0, 0, w, h, 0, GRAPHITE if dark else "#F6F3EE")
    tiles(d, 110, 110, 180, BONE if dark else GRAPHITE)
    ink = "#ECE9E3" if dark else GRAPHITE
    dim = "#A8A398" if dark else "#6B665E"
    d.add("text.create", x=360, y=222, text="Tesela", size=128, font="Avenir Next", style="Demi Bold", color=ink)
    d.add("text.create", x=366, y=290, text="Qué ocupa tu disco, de un vistazo", size=40, font="Avenir Next", style="Regular", color=dim)
    name = "logotipo-oscuro" if dark else "logotipo-claro"
    d.add("document.save", path=os.path.join(OUT, name + ".vectorcraft"))
    d.run(name, [os.path.join(OUT, name + ".png")])
    subprocess.run([CLI, "convert", os.path.join(OUT, name + ".vectorcraft"), os.path.join(OUT, name + ".svg"), "--outline-text"], check=True, capture_output=True)


os.makedirs(OUT, exist_ok=True)
app_icon()
mark()
lockup(True)
lockup(False)
print("ok")
