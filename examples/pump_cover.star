# A pump cover: counterbored bolt holes on a circle, two ears and a row of vents.
PI = 3.141592653589793

t = param("t", 10*mm, min=6*mm, max=20*mm)
bolts = param("bolts", 6, min=4, max=12)
vents = param("vents", 5, min=3, max=5)
d, circle_d = 100*mm, 80*mm

# One ear with its hole, from the middle of the cover outwards, and its image.
ear = box(70*mm, 16*mm, t).move(x=35*mm)
ear_hole = cylinder(h=t + 2*mm, d=7*mm).move(x=60*mm)
cover = cylinder(h=t, d=d) + ear + ear.mirror("x")

# The holes open at the top of the cover, at z = t/2.
bolt_hole = hole(h=t + 1*mm, d=5.5*mm, counterbore_d=10*mm, counterbore_h=4*mm)
bolt_holes = bolt_hole.move(x=circle_d/2, z=t/2).rotate("z", 180*deg/bolts).circular_pattern(bolts)

pitch = 9*mm
vent = box(4*mm, 30*mm, t + 2*mm).move(x=-pitch*(vents - 1)/2)
cover = cover - [ear_hole, ear_hole.mirror("x"), bolt_holes, vent.linear_pattern(vents, x=pitch)]

part("cover", cover, material="aluminium_6061")
one = PI/4*((5.5*mm)*(5.5*mm)*(t - 4*mm) + (10*mm)*(10*mm)*(4*mm))
expect(bolt_holes.volume, approx(bolts*(one + PI/4*(5.5*mm)*(5.5*mm)*(1*mm)), rel=0.000001), "bolt holes")
expect(cover.center_of_mass.x, approx(0*mm, abs=0.000001*mm), "the cover is symmetric")
