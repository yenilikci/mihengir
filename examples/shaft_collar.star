# A shaft collar with a slit and a hole for the clamping screw.
PI = 3.141592653589793

shaft = param("shaft", 12*mm, min=6*mm, max=16*mm)
width = param("width", 11*mm, min=8*mm, max=20*mm)

outer, slit, screw_d, screw_x = 32*mm, 1.5*mm, 4.5*mm, 11.5*mm

ring = cylinder(h=width, d=outer) - cylinder(h=width + 2*mm, d=shaft)
# The slit goes from the bore outwards, through one side only.
cut = box(outer, slit, width + 2*mm).move(x=outer/2)
# The screw crosses the slit at a right angle.
screw = cylinder(h=outer + 2*mm, d=screw_d).rotate("x", 90*deg).move(x=screw_x)
slotted = ring - cut
collar = slotted - screw

part("collar", collar, material="mild_steel")
expect(ring.volume, approx(PI/4*(outer*outer - shaft*shaft)*width, rel=0.000001), "ring")
slot = slit*(outer - shaft)/2*width
expect(ring.volume - slotted.volume, approx(slot, rel=0.005), "what the slit removes")
# Along the middle of the screw, the ring reaches to the root of 16*16 - 11.5*11.5.
drilled = PI/4*screw_d*screw_d*(2*11.124*mm - slit)
expect(slotted.volume - collar.volume, approx(drilled, rel=0.02), "what the screw hole removes")
expect(collar.center_of_mass.y, approx(0*mm, abs=0.001*mm), "symmetric")
