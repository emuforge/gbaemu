#!/usr/bin/env python3
# Makes apps/gbaemu-lab/games.tsv from what `gbaemu-lab identify FOLDER` prints for a No-Intro set
# of the Game Boy Advance, by No-Intro's tags in the files' names (the harness's guides/rules.md,
# "Games"). It reads only that text, and never a game.
#
#   target/release/gbaemu-lab identify "GBA FOLDER" > gba.txt
#   tools/choose-games.py gba.txt apps/gbaemu-lab/games.tsv kept-names.txt
#
# kept-names.txt has each release with its file's name, and the files left out with the reason, to
# look over. It prints how many there are of each. A title's id and its releases never change once
# they are published: run this only for a new list, and add a release to the list by hand after.
import re
import sys
import unicodedata

HEADER = """\
# The releases that the lab runs (forge-sweep's games.rs has the format), for the Game Boy Advance.
# What identifies a game is the SHA-1 of its whole `.gba` file (`gbaemu-lab identify FILE`).
# Retail games only (the harness's guides/rules.md): those that Nintendo licensed, sold while the
# console was on the market. Prototypes, betas, demos, samples, kiosk, promo and debug cartridges,
# unlicensed, aftermarket and pirate games, later re-releases (Virtual Console, Switch, Classic
# Mini, collections, Limited Run Games and other later publishers), Game Boy Advance Video carts,
# e-Reader cards/apps, utility/test programs and bad dumps are not here. Files with the same data
# are one release. Made from the owner's No-Intro files by tools/choose-games.py, with No-Intro's
# names and an article put first. It has no game data.
"""

# A tag, or a part of one between commas, that leaves the file out.
OUT = re.compile(
    r"^(beta.*|proto.*|possible proto|prototype|demo.*|tech demo|sample|kiosk|debug.*|promo|unl"
    r"|pirate|aftermarket|homebrew|test program|not for resale|unknown|switch.*|limited run games"
    r"|evercade|retro-bit|piko interactive|qubyte classics|.*virtual console.*|.*collection.*"
    r"|.*switch online.*|classic mini.*|wii u.*|3ds.*|gamecube.*|club nintendo.*|pokemon box"
    r"|ds expansion cartridge|rewritable cartridge|sdk .*|hot mario campaign"
    r"|gba video.*|e-reader.*|ereader.*|play-yan.*|mb2gba.*|multiboot.*|program"
    r"|kiosk video.*|video.*|event.*|distribution.*|competition.*|tournament.*"
    r"|\d{4}-\d\d-[\dx]{2}|(january|february|march|april|may|june|july|august|september|october"
    r"|november|december), \d{4})$",
    re.I,
)

# Titles that are videos, utilities, test carts, or non-game cartridges.
NOT_GAMES = re.compile(
    r"^(Game Boy Advance Video\b|GBA Video\b|Action Replay\b|GameShark\b|CodeBreaker\b"
    r"|Card e-Reader\b|e-Reader\b|AGS Aging Cartridge\b|Advance Game Port\b|Play-Yan\b"
    r"|Nintendo MP3 Player\b|Campho Advance\b|Famicom Mini\b.*Promo|Classic NES Series\b.*Demo"
    r"|Game Boy Player Start-Up Disc\b|Pokemon.*Distribution\b|Berry Program Update\b"
    r"|Aura Mew\b|Mystic Ticket\b|Old Sea Map\b|Aurora Ticket\b|Eon Ticket\b"
    r"|Doel Deoxys\b|Space C Deoxys\b|10 ANIV\b|10th Anniversary\b"
    r"|Shinsei\b|Pokepark\b.*Distribution|Jirachi.*Bonus)",
    re.I,
)

REGIONS = {
    "USA", "Europe", "Japan", "Germany", "France", "Australia", "Spain", "Italy", "Brazil",
    "Korea", "World", "Canada", "Netherlands", "Sweden", "UK", "United Kingdom", "China", "Asia",
    "Taiwan", "Hong Kong", "Scandinavia", "Denmark", "Norway", "Finland", "Russia", "Poland",
    "Greece",
}
LANGUAGES = re.compile(r"^([A-Z][a-z](-[A-Z]{2,3})?)([,+]([A-Z][a-z](-[A-Z]{2,3})?))*$")


def slug(s):
    s = unicodedata.normalize("NFKD", s).encode("ascii", "ignore").decode().replace("'", "")
    return re.sub(r"[^a-z0-9]+", "-", s.lower()).strip("-")


def fit(name, most=120):
    """A name of at most `most` letters, as the database takes them: a longer one ends before the
    last ' + ' or ' - ' that fits (a multicart's list of games), or else the last space."""
    if len(name) <= most:
        return name
    cuts = [name[: most + 1].rsplit(sep, 1)[0] for sep in (" + ", " - ") if sep in name[: most + 1]]
    if not cuts and " " in name[: most + 1]:
        cuts = [name[: most + 1].rsplit(" ", 1)[0]]
    return max(cuts, key=len).rstrip() if cuts else name[:most]


def display(t):
    parts = t.split(" - ")
    m = re.match(r"^(.*), (The|A|An|Les|La|Le|Die|Der|Das|El|Il)$", parts[0])
    if m:
        parts[0] = f"{m.group(2)} {m.group(1)}"
    return fit(" - ".join(parts))


def read(path):
    with open(path, encoding="utf-8") as f:
        for line in f:
            line = line.rstrip("\n")
            if not line:
                continue
            key, name = line.split("\t", 1)
            yield key, name


kept, left, seen = [], [], {}
for key, name in read(sys.argv[1]):
    stem = name[:-4] if name.lower().endswith(".zip") else name
    tags = re.findall(r"\(([^)]*)\)", stem)
    title = re.split(r" \(", stem, maxsplit=1)[0].strip()
    why = [t for t in tags if OUT.match(t) or any(OUT.match(p) for p in t.split(", "))]
    if "[" in stem:
        why.append("bad dump")
    if NOT_GAMES.match(title):
        why.append("not a game")
    if "[BIOS]" in stem.upper():
        why.append("bios")
    if why:
        left.append((name, why[0]))
        continue
    if key in seen:
        left.append((name, "same data as " + seen[key]))
        continue
    seen[key] = name
    kept.append((key, title, tags, name))

rows = []
for key, title, tags, name in kept:
    region = next((t for t in tags if all(r in REGIONS for r in t.split(", "))), "")
    extra = [t for t in tags if t != region and not LANGUAGES.match(t)]
    tid, disp = slug(display(title)), display(title)
    rel = "-".join(filter(None, [slug(region)] + [slug(t) for t in extra] + [key[:8]]))
    if len(rel) > 64:
        rel = "-".join(filter(None, [slug(region), key[:8]]))
    rows.append((key, tid, rel, disp, name))

# An id has at most 64 letters, and with a release under 90 (forge-sweep's games.rs): a longer one
# ends at the last whole word that fits.
longest = {}
for key, tid, rel, disp, name in rows:
    longest[tid] = max(longest.get(tid, 0), len(rel))
short = {}
used_short = set()
for tid, rel in sorted(longest.items()):
    max_len = min(64, 89 - 1 - rel)
    cut = tid if len(tid) <= max_len else tid[: max_len + 1].rsplit("-", 1)[0]
    if cut in used_short:
        # Disambiguate rare collision deterministically
        idx = 2
        while f"{cut[:max_len - 2]}-{idx}" in used_short:
            idx += 1
        cut = f"{cut[:max_len - 2]}-{idx}"
    used_short.add(cut)
    short[tid] = cut
rows = [(key, short[tid], rel, disp, name) for key, tid, rel, disp, name in rows]
rows.sort(key=lambda r: (r[1], r[2]))

# One name for each title: the USA release's, else the first by region, and the others as aliases.
ORDER = ["usa", "world", "europe", "japan"]
names = {}
for key, tid, rel, disp, name in rows:
    rank = next((n for n, r in enumerate(ORDER) if rel.startswith(r)), len(ORDER))
    names.setdefault(tid, []).append((rank, disp))
chosen = {tid: min(all_)[1] for tid, all_ in names.items()}
aliases = {tid: "|".join(sorted({d for _, d in all_} - {chosen[tid]})) for tid, all_ in names.items()}

with open(sys.argv[2], "w", encoding="utf-8") as f:
    f.write(HEADER)
    for key, tid, rel, disp, name in rows:
        f.write(f"{key}\t{tid}\t{rel}\t{chosen[tid]}\t\t{aliases[tid]}\t\n")
with open(sys.argv[3], "w", encoding="utf-8") as f:
    for key, tid, rel, disp, name in rows:
        f.write(f"gba\t{rel}\t{name}\n")
    for name, why in sorted(left):
        f.write(f"left out\t{why}\t{name}\n")

print(f"kept {len(rows)} releases of {len(names)} titles; left out {len(left)}")
reasons = {}
for _, why in left:
    why = "same data" if why.startswith("same data") else why.lower()
    why = "dated" if why and why[0].isdigit() else why
    reasons[why] = reasons.get(why, 0) + 1
print("left out by reason:", sorted(reasons.items(), key=lambda x: -x[1])[:20])
other = {}
for key, title, tags, name in kept:
    for t in tags:
        other[t] = other.get(t, 0) + 1
print("top tags kept:", sorted(other.items(), key=lambda x: -x[1])[:25])
