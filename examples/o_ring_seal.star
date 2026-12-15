# A round cover plate with a groove, and the O-ring that lies in it.
PI = 3.141592653589793

ring_r = param("ring_r", 17*mm, min=10*mm, max=20*mm)
cord = param("cord", 3*mm, min=1.5*mm, max=4*mm)

plate_d, plate_h = 56*mm, 8*mm
groove_w = cord*1.35
groove_h = cord*0.75

plate = cylinder(h=plate_h, d=plate_d)
ring = cylinder(h=groove_h + 1*mm, r=ring_r + groove_w/2)
ring = ring - cylinder(h=groove_h + 3*mm, r=ring_r - groove_w/2)
groove = ring.align(plate, z="max").move(z=1*mm)
cover = plate - groove

floor = plate.bbox.max.z - groove_h
o_ring = torus(ring_r, cord/2).move(z=floor + cord/2)

part("cover", cover, material="stainless_steel_316")
part("o_ring", o_ring)
expect((cover & o_ring).volume, 0*mm3, "the ring lies in the groove")
expect(o_ring.volume, approx(2*PI*PI*ring_r*cord*cord/4, rel=0.000001), "volume of the ring")
expect(o_ring.bbox.max.z - cover.bbox.max.z, approx(cord - groove_h, abs=0.001*mm), "squeeze")
