# A simplified hinge: two leaves and a pin. The leaves are centred on the pin, so it cannot close, and it has no screw holes.
PI = 3.141592653589793

width = param("width", 60*mm, min=30*mm, max=120*mm)
pin_d = param("pin_d", 4*mm, min=2*mm, max=5*mm)

leaf_l, leaf_t = 30*mm, 3*mm
knuckle_r = 4*mm
slack = 0.3*mm
third = width/3

def along_y(h, r):
    return cylinder(h=h, r=r).rotate("x", 90*deg)

# Leaf 1 has the two outer knuckles, leaf 2 the one in the middle.
plate = box(leaf_l, width, leaf_t).move(x=leaf_l/2)
bore = along_y(width + 2*mm, (pin_d + slack)/2)
room = knuckle_r + slack

outer = [along_y(third, knuckle_r).move(y=s*third) for s in (-1, 1)]
middle_gap = box(2*room, third + 2*slack, 10*mm)
leaf_1 = plate + outer - [middle_gap, bore]

ends = [box(2*room, third + 1*mm, 10*mm).move(y=s*(third + 0.5*mm)) for s in (-1, 1)]
leaf_2 = plate.rotate("z", 180*deg) + along_y(third, knuckle_r) - ends - bore

pin = along_y(width, pin_d/2)

part("leaf_1", leaf_1, material="mild_steel")
part("leaf_2", leaf_2, material="mild_steel")
part("pin", pin, material="stainless_steel_304")

# The volume of a leaf whose knuckles have this length together.
def leaf_volume(knuckles):
    # How far the knuckle covers the plate, on average over the thickness.
    covered = knuckle_r - leaf_t*leaf_t/(24*knuckle_r)
    ring = PI*(knuckle_r*knuckle_r - (pin_d + slack)*(pin_d + slack)/4)
    with_knuckle = ring + (leaf_l - covered)*leaf_t
    return knuckles*with_knuckle + (width - knuckles)*(leaf_l - room)*leaf_t

expect(leaf_1.volume, approx(leaf_volume(2*(third - slack)), rel=0.001), "volume of leaf 1")
expect(leaf_2.volume, approx(leaf_volume(third), rel=0.001), "volume of leaf 2")
expect((leaf_1 & leaf_2).volume, 0*mm3, "the leaves do not touch")
expect((pin & (leaf_1 + leaf_2)).volume, 0*mm3, "the pin turns freely")
