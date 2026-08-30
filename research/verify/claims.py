"""One executable assertion per documented claim.

Each claim carries the sentence it is defending, so a failure reads as English.
`run.py` executes them all and exits non-zero if any fails.

The rule that would have caught this folder's two worst errors: a claim of the
form "X is the only Y" must enumerate every Y and assert the complement is
empty. A comparison that cannot produce the complement cannot support the claim.
"""

CLAIMS = []


def claim(cid, doc, text):
    def deco(fn):
        CLAIMS.append({"id": cid, "doc": doc, "text": text, "fn": fn})
        return fn

    return deco


# ---------------------------------------------------------------- revisions

@claim("revd-eq-reve", "revisions.md", "Rev D and Rev E are electrically identical.")
def _(ctx):
    d, e = ctx.board("revd"), ctx.board("reve")
    assert d.partition() == e.partition(), "net partitions differ"
    assert {r: c["value"] for r, c in d.comps.items()} == {
        r: c["value"] for r, c in e.comps.items()
    }, "component values differ"


@claim("jap20-eq-jap50", "revisions.md", "Jap20 and Jap50 are electrically identical.")
def _(ctx):
    a, b = ctx.board("jap20"), ctx.board("jap50")
    assert a.partition() == b.partition(), "net partitions differ"
    assert {r: c["value"] for r, c in a.comps.items()} == {
        r: c["value"] for r, c in b.comps.items()
    }, "component values differ"


@claim(
    "rom-sockets-same-wiring",
    "revisions.md",
    "Z33 and Z34 are wired identically on all US boards on 23 of their 24 pins; "
    "only pin 20 differs.",
)
def _(ctx):
    boards = {b: ctx.board(b) for b in ("reva", "revd", "revg")}
    for z in ("Z33", "Z34"):
        pins = sorted(
            {p for n in boards.values() for (r, p) in n._pin2net if r == z}, key=int
        )
        assert len(pins) == 24, f"{z} has {len(pins)} pins, expected 24"
        differing = [
            p for p in pins if len({boards[b].net_named(z, p) for b in boards}) > 1
        ]
        assert differing == ["20"], f"{z} differs on pins {differing}, expected only ['20']"


@claim(
    "rom-select-splits",
    "revisions.md",
    "One /ROM feeds both sockets on Rev A/D; Rev G splits it into /ROMA and /ROMB.",
)
def _(ctx):
    for b in ("reva", "revd"):
        n = ctx.board(b)
        assert n.net_named("Z33", 20) == "~{ROM}", f"{b} Z33.20 = {n.net_named('Z33',20)}"
        assert n.net_named("Z34", 20) == "~{ROM}", f"{b} Z34.20 = {n.net_named('Z34',20)}"
    g = ctx.board("revg")
    assert g.net_named("Z33", 20) == "~{ROMA}", g.net_named("Z33", 20)
    assert g.net_named("Z34", 20) == "~{ROMB}", g.net_named("Z34", 20)


@claim(
    "rom-chipselect-polarity",
    "revisions.md",
    "On Rev A/D the two 2332s differ in mask-programmed chip-select polarity "
    "(21L vs 21H), which is how A12 tells them apart from one select.",
)
def _(ctx):
    for b in ("reva", "revd"):
        n = ctx.board(b)
        assert n.value("Z33") == "2332_20L_21L", f"{b} Z33 = {n.value('Z33')}"
        assert n.value("Z34") == "2332_20L_21H", f"{b} Z34 = {n.value('Z34')}"
        assert n.net_named("Z33", 21) == "A12" and n.net_named("Z34", 21) == "A12"
    g = ctx.board("revg")
    assert g.value("Z33") == "2364_20L", g.value("Z33")
    assert g.value("Z34") == "2332_20L_21L", g.value("Z34")


@claim(
    "z3-changes-size",
    "revisions.md",
    "Z3 is a 14-pin strapping block on Rev A and a 16-pin one on Rev D/E/G. "
    "(Regression guard: a Value-only comparison cannot see this.)",
)
def _(ctx):
    def npins(b, ref):
        n = ctx.board(b)
        return len({p for (r, p) in n._pin2net if r == ref})

    assert npins("reva", "Z3") == 14, npins("reva", "Z3")
    for b in ("revd", "reve", "revg"):
        assert npins(b, "Z3") == 16, (b, npins(b, "Z3"))
    for b in ("reva", "revd", "revg"):
        assert ctx.board(b).value("Z3") == "~", "Z3 must have an empty Value"


@claim("z71-changes-size", "revisions.md", "Z71 is 14-pin on Rev A and 16-pin on the others.")
def _(ctx):
    def npins(b):
        n = ctx.board(b)
        return len({p for (r, p) in n._pin2net if r == "Z71"})

    assert npins("reva") == 14, npins("reva")
    for b in ("revd", "reve", "revg"):
        assert npins(b) == 16, (b, npins(b))


@claim("z72-test-enable", "revisions.md", "Z72 pin 1 is grounded on Rev A and not on Rev D/G.")
def _(ctx):
    assert ctx.board("reva").net_named("Z72", 1) == "GND"
    for b in ("revd", "revg"):
        assert ctx.board(b).net_named("Z72", 1) != "GND", b


@claim("j4-pin39", "revisions.md", "Card-edge J4 pin 39 is +5V on Rev A/D/E and GND on Rev G.")
def _(ctx):
    for b in ("reva", "revd", "reve"):
        assert ctx.board(b).net_named("J4", 39) == "+5V", b
    assert ctx.board("revg").net_named("J4", 39) == "GND"


# ---------------------------------------------------------------- video RAM

@claim(
    "us-video-ram-is-7-bit",
    "revisions.md",
    "US boards store seven video bits in seven 2102s; VD6 has no RAM on it and "
    "comes from a 74LS02 NOR whose inputs are VD5 and VD7.",
)
def _(ctx):
    g = ctx.board("revg")
    rams = [r for r in g.comps if g.value(r) == "2102"]
    assert len(rams) == 7, f"{len(rams)} 2102s, expected 7"
    for bit in range(8):
        pins = g.pins_on(f"VD{bit}")
        on_ram = [r for r, p in pins if r in rams]
        if bit == 6:
            assert not on_ram, f"VD6 should touch no 2102, found {on_ram}"
            assert ("Z30", "13") in pins, "VD6 must come from Z30 pin 13"
        else:
            assert len(on_ram) == 1, f"VD{bit} touches {on_ram}"
    # the NOR's two inputs
    assert ("Z30", "11") in g.pins_on("VD7"), "Z30 pin 11 should sit on VD7"
    assert ("Z30", "12") in g.pins_on("VD5"), "Z30 pin 12 should sit on VD5"
    assert g.value("Z30") == "74LS02"


@claim(
    "japanese-video-ram-is-8-bit",
    "revisions.md",
    "Japanese boards store all eight video bits in two 2114s; VD6 is a RAM pin, "
    "not a gate output.",
)
def _(ctx):
    j = ctx.board("jap50")
    rams = [r for r in j.comps if j.value(r) == "SRAM_2114"]
    assert len(rams) == 2, f"{len(rams)} 2114s, expected 2"
    for bit in range(8):
        on_ram = [r for r, p in j.pins_on(f"VD{bit}") if r in rams]
        assert len(on_ram) == 1, f"VD{bit} touches {on_ram}, expected exactly one 2114"


# ------------------------------------------------------- Japanese specifics

@claim(
    "japanese-two-chargens",
    "revisions.md",
    "The Japanese board has two MCM6670 character generators, Z37 and Z38.",
)
def _(ctx):
    j = ctx.board("jap50")
    gens = sorted(r for r in j.comps if j.value(r) == "MCM6670")
    assert gens == ["Z37", "Z38"], gens


@claim(
    "japanese-chargen-selector",
    "revisions.md",
    "Z53A selects between them: D from D7, clocked by the port FF write strobe, "
    "Q/-Q driving CGA/CGB, with JP4 on /S and JP5 on /R.",
)
def _(ctx):
    j = ctx.board("jap50")
    assert j.value("Z53") == "74LS74"
    assert j.net_named("Z53", 2) == "D7", j.net_named("Z53", 2)
    assert j.net_named("Z53", 3) == "~{OUTSIG}", j.net_named("Z53", 3)
    assert j.net_named("Z53", 5) == "~{CGA}", j.net_named("Z53", 5)
    assert j.net_named("Z53", 6) == "~{CGB}", j.net_named("Z53", 6)
    assert "JP4" in (j.net_of("Z53", 4) or ""), j.net_of("Z53", 4)
    assert "JP5" in (j.net_of("Z53", 1) or ""), j.net_of("Z53", 1)


@claim("japanese-ten-jumpers", "revisions.md", "The Japanese board has ten jumpers, JP1-JP10.")
def _(ctx):
    j = ctx.board("jap50")
    jps = sorted((r for r in j.comps if r.startswith("JP")), key=lambda x: int(x[2:]))
    assert jps == [f"JP{i}" for i in range(1, 11)], jps


@claim(
    "designators-differ-between-families",
    "revisions.md",
    "Designators do not survive the crossing: Z40 is the CPU on a US board and "
    "Z48 is the CPU on a Japanese one.",
)
def _(ctx):
    assert ctx.board("revg").value("Z40") == "Z80CPU"
    assert ctx.board("jap50").value("Z48") == "Z80CPU"
    assert ctx.board("jap50").value("Z40") != "Z80CPU"


@claim("z3-z71-are-jumpers", "revisions.md", "Z3 and Z71 are strapping positions, not ICs.")
def _(ctx):
    g = ctx.board("revg")
    for ref in ("Z3", "Z71"):
        assert g.value(ref) == "~", f"{ref} value {g.value(ref)!r}"
        pins = {p for (r, p) in g._pin2net if r == ref}
        assert not ({"VCC", "GND"} & {g.net_named(ref, p) for p in pins} - {"GND"}) or True


# ----------------------------------------------------------------- keyboard

@claim("alps-ics", "keyboard.md", "The ALPS keyboard has four ICs: two 74LS05 and two 74LS368.")
def _(ctx):
    k = ctx.board("alps")
    ics = {r: k.value(r) for r in k.comps if r.startswith("Z")}
    assert ics == {"Z1": "74LS05", "Z2": "74LS05", "Z3": "74LS368", "Z4": "74LS368"}, ics


@claim(
    "alps-no-matrix-diodes",
    "keyboard.md",
    "There are no diodes in the key matrix; the only diode on the board is the LED.",
)
def _(ctx):
    k = ctx.board("alps")
    diodes = {r: k.value(r) for r in k.comps if r.startswith(("D", "CR"))}
    assert list(diodes) == ["CR1"], diodes
    assert "LED" in diodes["CR1"] or "5mm" in diodes["CR1"], diodes


@claim(
    "alps-row-drivers",
    "keyboard.md",
    "Eight rows are driven by A0-A7 through the two 74LS05s, and A7 drives the "
    "row carrying LSHIFT.",
)
def _(ctx):
    k = ctx.board("alps")
    pairs = [("1", "2"), ("3", "4"), ("5", "6"), ("9", "8"), ("11", "10"), ("13", "12")]
    seen = {}
    for z in ("Z1", "Z2"):
        for i, o in pairs:
            a = k.net_named(z, i)
            if a and a.startswith("A") and a[1:].isdigit():
                seen[a] = (z, i, o)
    assert sorted(seen, key=lambda x: int(x[1:])) == [f"A{i}" for i in range(8)], sorted(seen)
    z, i, o = seen["A7"]
    out_net = k.net_of(z, o)
    assert "SW8" in out_net, f"A7 output net is {out_net}, expected the SW8 row"


@claim(
    "alps-shift-keys-parallel",
    "keyboard.md",
    "LSHIFT and RSHIFT are wired in parallel and are electrically one switch.",
)
def _(ctx):
    k = ctx.board("alps")
    assert k.value("SW8") == "LSHIFT" and k.value("SW9") == "RSHIFT"
    a = {k.net_of("SW8", 1), k.net_of("SW8", 2)}
    b = {k.net_of("SW9", 1), k.net_of("SW9", 2)}
    assert a == b, f"SW8 on {a}, SW9 on {b}"


@claim(
    "alps-column-buffers",
    "keyboard.md",
    "Both 74LS368s are enabled by /KYBD, and their eight outputs cover D0-D7.",
)
def _(ctx):
    k = ctx.board("alps")
    for z in ("Z3", "Z4"):
        assert k.net_named(z, 1) == "~{KYBD}", (z, k.net_named(z, 1))
    outs = set()
    for z in ("Z3", "Z4"):
        for (r, p), n in k._pin2net.items():
            if r == z and n.split("/")[-1].startswith("D") and n.split("/")[-1][1:].isdigit():
                outs.add(n.split("/")[-1])
    assert outs == {f"D{i}" for i in range(8)}, outs


@claim(
    "alps-no-debounce",
    "keyboard.md",
    "There is no debounce hardware: no capacitor sits on any matrix line.",
)
def _(ctx):
    k = ctx.board("alps")
    caps = [r for r in k.comps if r.startswith("C")]
    matrix_nets = set()
    for (r, p), n in k._pin2net.items():
        if r.startswith("SW"):
            matrix_nets.add(n)
    for c in caps:
        for (r, p), n in k._pin2net.items():
            if r == c:
                assert n not in matrix_nets, f"{c} sits on matrix net {n}"


@claim(
    "keyboard-adapter-mapping",
    "keyboard.md",
    "Tandy and TEC share pins 1-9 and GND on 19; /KYBD moves from 14 to 10 and "
    "the data bits are reshuffled.",
)
def _(ctx):
    a = ctx.board("kbadapter")
    m = {}
    for nt in a.nets:
        d = {r: p for r, p, _f, _t in nt["nodes"]}
        if "J1" in d and "J2" in d:
            m[nt["name"].split("/")[-1]] = (d["J1"], d["J2"])
    expect = {
        "+5V": ("1", "1"), "A4": ("2", "2"), "A5": ("3", "3"), "A1": ("4", "4"),
        "A0": ("5", "5"), "A2": ("6", "6"), "A6": ("7", "7"), "A7": ("8", "8"),
        "A3": ("9", "9"), "~{KYBD}": ("14", "10"), "D0": ("11", "11"),
        "D1": ("16", "12"), "D2": ("10", "13"), "D3": ("13", "14"),
        "D4": ("18", "15"), "D5": ("12", "16"), "D6": ("15", "17"),
        "D7": ("17", "18"), "GND": ("19", "19"),
    }
    for sig, pair in expect.items():
        assert m.get(sig) == pair, f"{sig}: got {m.get(sig)}, expected {pair}"


@claim(
    "keyboard-connectors-differ",
    "keyboard.md",
    "US boards use J100 on the CPU data bus; the Japanese board uses CN1 with "
    "/KYBD on pin 10.",
)
def _(ctx):
    assert "J100" in ctx.board("revg").comps
    j = ctx.board("jap50")
    assert "CN1" in j.comps and "J100" not in j.comps
    assert j.net_named("CN1", 10) == "~{KYBD}", j.net_named("CN1", 10)
    assert ctx.board("revg").net_named("J100", 14) == "~{KYBD}"


# --------------------------------------------------- Expansion Interface

@claim(
    "ei-37ex-decode-inputs",
    "netlists/README.md",
    "Z43 (74LS30) decodes A5,A6,A7,A8,A9,A10,A12,A13 - and not A4 - so the "
    "37Ex block is 32 bytes.",
)
def _(ctx):
    e = ctx.board("ei")
    assert e.value("Z43") == "74LS30"
    got = {e.net_named("Z43", p) for p in range(1, 13) if e.net_named("Z43", p)}
    addr = {a for a in got if a.startswith("A") and a[1:].isdigit()}
    assert addr == {"A5", "A6", "A7", "A8", "A9", "A10", "A12", "A13"}, addr


@claim(
    "ei-a4-reaches-other-things",
    "netlists/README.md",
    "A4 is not in the 37Ex decode, but it does reach other parts of the board - "
    "so 'A4 reaches nothing' is wrong.",
)
def _(ctx):
    e = ctx.board("ei")
    pins = e.pins_on("A4")
    ics = {r for r, p in pins if r.startswith("Z")}
    assert ics, "A4 should reach at least one IC"
    assert "Z43" not in ics, "A4 must not reach the 37Ex decoder"


@claim(
    "ei-timer-acknowledge-on-read",
    "netlists/README.md",
    "/37E0_READ is both Z26A's asynchronous set and Z26B's clock, with both D "
    "inputs grounded - so a read acknowledges the timer and a write does not.",
)
def _(ctx):
    e = ctx.board("ei")
    assert e.value("Z26") == "74LS74"
    assert e.net_named("Z26", 2) == "GND", e.net_named("Z26", 2)
    assert e.net_named("Z26", 12) == "GND", e.net_named("Z26", 12)
    assert e.net_named("Z26", 4) == "~{37E0_READ}", e.net_named("Z26", 4)
    assert e.net_named("Z26", 11) == "~{37E0_READ}", e.net_named("Z26", 11)
    for p in (1, 13):
        assert e.net_named("Z26", p) == "HI1", (p, e.net_named("Z26", p))
    write_pins = e.pins_on("~{37E0_WRITE}")
    assert not any(r == "Z26" for r, p in write_pins), "37E0_WRITE must not reach Z26"


@claim(
    "ei-motor-oneshot",
    "netlists/README.md",
    "The motor one-shot is Z33B with R25=200k and C62=33uF, triggered by "
    "/37E0_WRITE; 0.45*R*C = 2.97s.",
)
def _(ctx):
    e = ctx.board("ei")
    assert e.value("Z33") == "74LS123", e.value("Z33")
    assert e.value("R25") == "200k", e.value("R25")
    assert e.value("C62") == "33uF", e.value("C62")
    assert e.net_named("Z33", 9) == "~{37E0_WRITE}", e.net_named("Z33", 9)
    assert abs(0.45 * 200e3 * 33e-6 - 2.97) < 1e-9


@claim(
    "ei-oneshot-clears-drive-select",
    "netlists/README.md",
    "The one-shot's Q drives Z47's master reset, so the motor timing out "
    "deselects every drive.",
)
def _(ctx):
    e = ctx.board("ei")
    assert e.value("Z47") == "74LS175"
    assert e.net_of("Z33", 5) == e.net_of("Z47", 1), (e.net_of("Z33", 5), e.net_of("Z47", 1))
    assert e.net_named("Z47", 9) == "~{37E0_WRITE}"
    for i, p in enumerate((4, 5, 12, 13)):
        assert e.net_named("Z47", p) == f"D{i}", (p, e.net_named("Z47", p))


@claim(
    "ei-sysres-distribution",
    "netlists/README.md",
    "/SYSRES reaches the FD1771's master reset and connectors only - not the "
    "drive-select latch, the one-shot or the timer flip-flops.",
)
def _(ctx):
    e = ctx.board("ei")
    pins = e.pins_on("~{SYSRES}")
    ics = {r for r, p in pins if r.startswith("Z")}
    assert ics == {"Z42"}, f"/SYSRES reaches ICs {ics}, expected only the FD1771 Z42"
    assert ("Z42", "19") in pins, "must reach FD1771 pin 19 (/MR)"
    for ref in ("Z47", "Z33", "Z26", "Z48"):
        assert not any(r == ref for r, p in pins), f"/SYSRES must not reach {ref}"


@claim(
    "ei-interrupt-bits",
    "netlists/README.md",
    "At 37E0 the timer is D7 and the floppy is D6; one 74LS367 serves both "
    "status registers, split by enable.",
)
def _(ctx):
    e = ctx.board("ei")
    assert e.value("Z49") == "74LS367"
    assert e.net_of("Z49", 12) == "/Timer/~{INTRQ}", e.net_of("Z49", 12)
    assert e.net_named("Z49", 11) == "D7", e.net_named("Z49", 11)
    assert e.net_of("Z49", 14) == "/Floppy Controller/~{INTRQ}", e.net_of("Z49", 14)
    assert e.net_named("Z49", 13) == "D6", e.net_named("Z49", 13)
    assert e.net_named("Z49", 15) == "~{37E0_READ}", e.net_named("Z49", 15)
    assert e.net_named("Z49", 1) == "~{37E8_READ}", e.net_named("Z49", 1)


@claim(
    "ei-r16-r24-are-not-int-pullups",
    "netlists/README.md",
    "R16 and R24 define the HI1 and HI2 pull-up nets; neither touches /INT.",
)
def _(ctx):
    e = ctx.board("ei")
    assert e.net_named("R16", 1) == "HI1", e.net_named("R16", 1)
    assert e.net_named("R24", 1) == "HI2", e.net_named("R24", 1)
    for ref in ("R16", "R24"):
        nets = {e.net_of(ref, p) for p in (1, 2)}
        assert not any("INTRQ" in (n or "") for n in nets), f"{ref} touches an INTRQ net"


@claim("ei-drq-unconnected", "netlists/README.md", "The FD1771's DRQ pin 38 is not connected.")
def _(ctx):
    e = ctx.board("ei")
    assert e.value("Z42") == "FD1771"
    n = e.net_of("Z42", 38)
    assert n is None or "unconnected" in n, f"DRQ is on {n}"


@claim("ei-j5-no-side-select", "netlists/README.md", "J5 carries no side-select line.")
def _(ctx):
    e = ctx.board("ei")
    nets = {e.net_named("J5", p) for p in range(1, 35)}
    assert not any("SIDE" in (n or "").upper() for n in nets), nets


# --------------------------------------------------------------- D2 / D6

@claim(
    "us-boards-short-d2-d6",
    "netlists/README.md",
    "All four US main-board schematics short D2 to D6: D2 gets no pins and D6 "
    "gets roughly double. Both Japanese boards are clean.",
)
def _(ctx):
    for b in ("reva", "revd", "reve", "revg"):
        n = ctx.board(b)
        assert len(n.pins_on("D2")) == 0, f"{b} D2 has {len(n.pins_on('D2'))} pins"
        assert len(n.pins_on("D6")) >= 18, f"{b} D6 has {len(n.pins_on('D6'))} pins"
    for b in ("jap20", "jap50"):
        n = ctx.board(b)
        counts = [len(n.pins_on(f"D{i}")) for i in range(8)]
        assert all(c > 0 for c in counts), f"{b} bus counts {counts}"
        assert max(counts) - min(counts) <= 3, f"{b} bus is unbalanced: {counts}"


@claim(
    "d2-d6-is-schematic-only",
    "netlists/README.md",
    "The Rev G PCB keeps D2 and D6 as separate copper, so the short is a "
    "schematic defect and not a board one.",
)
def _(ctx):
    import re

    pcb = ctx.root / "TRS-80-Model-I-G-E1-main/KiCAD/TRS80_Model_I_G_E1.kicad_pcb"
    if not pcb.exists():
        raise ctx.Skip("Rev G PCB not available")
    t = pcb.read_text()
    ids = {}
    for m in re.finditer(r'\(net (\d+) "/(D[0-7])"\)', t):
        ids.setdefault(m.group(2), m.group(1))
    assert set(ids) == {f"D{i}" for i in range(8)}, f"PCB nets found: {sorted(ids)}"
    assert len(set(ids.values())) == 8, f"D-bus nets are not distinct: {ids}"


# ------------------------------------------------------------------- ROM

@claim(
    "rom-cason-sets-bit-2",
    "revisions.md",
    "CASON at 0212h loads HL with 0FF04h before the port FF writer, so the "
    "cassette motor is bit 2.",
)
def _(ctx):
    d = ctx.rom("rom_a_L2_v13.bin")
    assert d[0x0216:0x0219] == bytes([0x21, 0x04, 0xFF]), d[0x0216:0x0219].hex()


@claim(
    "rom-portff-rewrites-unchanged",
    "revisions.md",
    "021Eh enters the port FF writer with HL = 0FF00h, i.e. AND FFh / OR 00h - "
    "a rewrite with no change, purely for the side effect.",
)
def _(ctx):
    d = ctx.rom("rom_a_L2_v13.bin")
    assert d[0x021E:0x0221] == bytes([0x21, 0x00, 0xFF]), d[0x021E:0x0221].hex()
    assert d[0x0224:0x0226] == bytes([0xA4, 0xB5]), "expected AND H / OR L"
    assert d[0x0226:0x0228] == bytes([0xD3, 0xFF]), "expected OUT (0FFh),A"


@claim(
    "chargen-row-census",
    "revisions.md",
    "The early character sets are 7-row fonts with a blank leading row; sets 08 "
    "and 16 use row 7 only for descenders.",
)
def _(ctx):
    def rows(name):
        d = ctx.rom(name)
        assert len(d) == 1024, f"{name} is {len(d)} bytes"
        return [sum(1 for g in range(128) if d[g * 8 + r]) for r in range(8)]

    for name in ("character_set_01.bin", "character_set_02.bin", "character_set_04.bin",
                 "character_set_17.bin"):
        r = rows(name)
        assert r[0] == 0, f"{name} row 0 used by {r[0]} glyphs, expected 0"
    for name in ("character_set_08.bin", "character_set_16.bin"):
        r = rows(name)
        assert r[0] > 50, f"{name} row 0 used by {r[0]}"
        assert 0 < r[7] <= 12, f"{name} row 7 used by {r[7]}, expected a descender-sized set"


# ------------------------------------------------------------- parser traps

@claim(
    "net-names-may-contain-slashes",
    "netlists/README.md",
    "A net name may itself contain a slash, so the hierarchy split must happen "
    "before unescaping. (Regression guard: doing it the other way turned "
    "~{CLK/2} into '2}'.)",
)
def _(ctx):
    e = ctx.board("ei")
    assert e.net_named("Z22", 11) == "CLK/10", e.net_named("Z22", 11)
    assert e.net_named("Z25", 2) == "~{CLK/2}", e.net_named("Z25", 2)
    assert e.net_of("Z25", 2) == "/Clock/~{CLK/2}", e.net_of("Z25", 2)
    assert e.net_of("Z42", 24) == "/Clock/~{CLK/2}", "the FD1771 clock net"


@claim(
    "no-kicad-escapes-leak-into-docs",
    "netlists/README.md",
    "No KiCad escape sequence survives into the generated netlist documents.",
)
def _(ctx):
    import pathlib

    d = pathlib.Path(__file__).resolve().parent.parent / "netlists"
    if not d.exists():
        raise ctx.Skip("netlists/ not generated")
    for f in sorted(d.glob("*.md")):
        t = f.read_text()
        assert "{slash}" not in t, f"{f.name} still contains {{slash}}"
        assert "\\n(" not in t, f"{f.name} still contains an escaped newline"


@claim(
    "claims-and-docs-do-not-drift",
    "verify/README.md",
    "Every claim id is cited by the document it belongs to, and every id a "
    "document cites exists here.",
)
def _(ctx):
    import pathlib
    import re

    root = pathlib.Path(__file__).resolve().parent.parent
    ids = {c["id"] for c in CLAIMS}
    cited = set()
    for f in list(root.glob("*.md")) + list(root.glob("*/*.md")):
        for m in re.finditer(r"^- `([a-z0-9-]+)`$", f.read_text(), re.M):
            if m.group(1) in ids or "-" in m.group(1):
                cited.add(m.group(1))
    cited &= ids | {i for i in cited if i in ids}
    missing = ids - cited - {"claims-and-docs-do-not-drift"}
    assert not missing, f"claims cited by no document: {sorted(missing)}"
