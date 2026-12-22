#!/usr/bin/env python3
"""Regenerate three original, synthetic Field Atlas editions with OpenZIM's writer.
Run: python -m pip install 'libzim==4.1.0'; python scripts/fixtures.py
The writer chooses a fresh UUID on regeneration; article contents are deterministic.
"""
from pathlib import Path
import html
import random
import struct
import zlib
from libzim.writer import Creator, Item, StringProvider, Hint
from libzim.reader import Archive

OUT = Path(__file__).resolve().parents[1] / "fixtures"
EDITIONS = ["base", "update-1", "update-2"]

class Asset(Item):
    def __init__(self, path, title, mime, data):
        self.path, self.title, self.mime, self.data = path, title, mime, data
    def get_path(self): return self.path
    def get_title(self): return self.title
    def get_mimetype(self): return self.mime
    def get_contentprovider(self): return StringProvider(self.data)
    def get_hints(self): return {Hint.FRONT_ARTICLE: self.mime == "text/html"}

def picture():
    def chunk(typ, data):
        return (struct.pack(">I", len(data)) + typ + data +
                struct.pack(">I", zlib.crc32(typ + data) & 0xffffffff))
    w = 256
    rand = random.Random(9713)
    rows = bytearray()
    for y in range(w):
        rows.append(0)
        for x in range(w):
            noise = rand.randrange(-11,12)
            water = abs(x - 120 - (y//8 % 13)) < 12
            color = (55,120,158) if water else (78+x//6,121+y//7,75)
            rows.extend(max(0,min(255,c+noise)) for c in color)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR",struct.pack(">2I5B",w,w,8,2,0,0,0)) +
            chunk(b"IDAT",zlib.compress(rows)) + chunk(b"IEND",b""))

def page(title, body, home="index.html"):
    return (f'<!doctype html><html lang="en"><head><meta charset="utf-8"><title>{html.escape(title)}</title></head>'
            f'<body><nav><a href="{home}">Field Atlas</a></nav><h1>{html.escape(title)}</h1>{body}</body></html>').encode()

def make(version, filename):
    assets = {}
    def add(path, title, body, home="index.html"):
        assets[path] = Asset(path,title,"text/html",page(title,body,home))
    stages = ["Base survey", "Summer revision", "Autumn revision"]
    timings = ["08:00","08:30","09:00"]
    add("index.html","Field Atlas", f'<p>Edition {version+1}: {stages[version]}. An original, fictional atlas for offline fieldwork.</p><ul><li><a href="guides/shore.html">Shore walk</a></li><li><a href="guides/reed.html">Reed beds</a></li></ul><img alt="Field map" src="assets/map.png">')
    add("guides/shore.html","Shore walk",f'<p>The shore observation walk begins at {timings[version]}. Follow the east bank to the blue bridge.</p><a href="reed.html">Reed beds</a><img alt="Survey map" src="../assets/map.png">',"../index.html")
    add("guides/reed.html","Reed beds",'<p>Listen at the edge of the reeds. Note the direction of the wind before recording a call.</p>',"../index.html")
    add("guides/озеро.html","Озеро",'<p>Полевой атлас. Тропа идёт вдоль озера.</p>',"../index.html")
    if version == 0: add("guides/old-pier.html","Old pier","<p>The archival landing point.</p>","../index.html")
    if version >= 1: add("guides/bridge.html","Blue bridge","<p>Meet by the blue bridge at sunrise.</p>","../index.html")
    if version == 2: add("guides/lagoon.html","Lagoon","<p>New sampling station at the lagoon.</p>","../index.html")
    # Non-repeating field logs make measuring updates against a realistic mix of unchanged
    # compressed prose/numbers and an uncompressed image more useful than an all-zero blob.
    zones = ["North bank","Wet meadow","Reed belt","East shore","Pine ridge","South marsh"]
    for i in range(144):
        r = random.Random(100_000+i)
        notes = ["<p>Model data only. Measurements for this fictional atlas are generated, not observations.</p><ul>"]
        for j in range(30):
            notes.append(f"<li>Plot {i:03d}-{j:02d}, station {r.randrange(10000):04d}: water {r.randrange(33,288)/10:.1f} cm, cloud {r.randrange(9)}/8, transect {r.randrange(10,950)} m, calls {r.randrange(31)}.</li>")
        notes.append("</ul>")
        add(f"survey/plot-{i:03d}.html",f"{zones[i%6]} · plot {i:03d}","".join(notes),"../index.html")
    image = picture()
    assets["assets/map.png"] = Asset("assets/map.png","Survey map","image/png",image)
    alias = "guides/shore.html" if version == 0 else "guides/bridge.html"
    with Creator(filename).config_compression("zstd").config_clustersize(32*1024).config_nbworkers(1).config_indexing(False,"eng") as z:
        z.set_mainpath("index.html")
        for key,value in {"Name":"folio-field-atlas","Title":"Field Atlas","Language":"eng","Creator":"FolioDelta project","Publisher":"FolioDelta","Description":"Fictional field notes and map","Date":f"2026-0{version+1}-01","License":"CC0-1.0"}.items():
            z.add_metadata(key,value)
        z.add_illustration(image,256,256)
        for a in assets.values(): z.add_item(a)
        z.add_redirection("start","Start the walk",alias,{Hint.FRONT_ARTICLE:True})
    a = Archive(filename)
    assert a.has_new_namespace_scheme and a.check()
    assert a.entry_count == len(assets)+1
    assert a.get_entry_by_path("start").get_redirect_entry().path == alias
    assert a.get_entry_by_path("assets/map.png").get_item().content.tobytes() == image
    for item in assets.values():
        assert a.get_entry_by_path(item.path).get_item().content.tobytes() == item.data
    print(f"{filename.name}: {a.entry_count} content entries, {filename.stat().st_size:,} bytes, official libzim checksum/content verified")

if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    for v,name in enumerate(EDITIONS): make(v,OUT / (name+".zim"))
