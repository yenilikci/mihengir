# A hexagonal standoff with a through hole.
PI = 3.141592653589793
SQRT3 = 1.7320508075688772

flats = param("flats", 10*mm, min=5.5*mm, max=24*mm)
length = param("length", 20*mm, min=3*mm, max=60*mm)
hole = param("hole", 4.3*mm, min=2*mm, max=5*mm)

def hexagon(flats, h):
    """A hexagonal bar: what three slabs have in common."""
    slab = box(flats, 2*flats, h)
    return slab & slab.rotate("z", 60*deg) & slab.rotate("z", 120*deg)

standoff = hexagon(flats, length) - cylinder(h=length + 2*mm, d=hole)

part("standoff", standoff, material="brass_c36000")
expect(
    standoff.volume,
    approx(SQRT3/2*flats*flats*length - PI/4*hole*hole*length, rel=0.000001),
    "volume",
)
expect(standoff.bbox.size.y, approx(2*flats/SQRT3, abs=0.001*mm), "across corners")
