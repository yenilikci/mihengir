# A motor plate with slots to tension the belt and pockets for two nuts, and a curved gusset.
PI = 3.141592653589793

width = param("width", 90*mm, min=70*mm, max=160*mm)
thickness = param("thickness", 6*mm, min=5*mm, max=12*mm)
leg = param("leg", 30*mm, min=20*mm, max=50*mm)

DEPTH = 60*mm
NUT_DEPTH = 3.2*mm
TOE = 4*mm

# The plate is drawn with all holes that go through it.
slots = [
    slot(14*mm, 5*mm).move(x=side*(width/2 - 14*mm), y=y)
    for side in (-1, 1)
    for y in (-20*mm, 20*mm)
]
screws = [circle(d=4.3*mm).move(y=y) for y in (-20*mm, 20*mm)]
outer = rectangle(width, DEPTH, r=6*mm)
plate = extrude(outer - circle(d=22*mm) - slots - screws, thickness)

# The pockets open at the top.
pocket = extrude(regular_polygon(6, flats=8*mm), 2*NUT_DEPTH)
for y in (-20*mm, 20*mm):
    plate = plate - pocket.move(y=y, z=thickness/2)

# The gusset: an L whose inner corner is a quarter of a circle.
size = leg + TOE
gusset = extrude(
    outline([
        (0, 0),
        (size, 0),
        (size, TOE),
        arc((TOE, size), center=(size, size)),
        (0, size),
    ]),
    5*mm,
)

part("plate", plate, material="aluminum_6061")
part("gusset", gusset, material="aluminum_6061")
expect(plate.bbox.size.x, approx(width, abs=0.001*mm), "width")
expect(
    gusset.volume,
    approx((size*size - PI/4*leg*leg)*5*mm, rel=0.000001),
    "volume of the gusset",
)
