# A cabinet handle: a bent rod on two feet that narrow upwards, with blind
# holes for screws.
PI = 3.141592653589793

length = param("length", 96*mm, min=60*mm, max=200*mm)
reach = param("reach", 32*mm, min=28*mm, max=60*mm)
rod = param("rod", 8*mm, min=6*mm, max=10*mm)
bend = 12*mm
foot_h = 10*mm

# The rod starts inside a foot, so that no faces lie on each other.
start = foot_h/2
path = [(-length/2, 0, start), (-length/2, 0, reach), (length/2, 0, reach), (length/2, 0, start)]
grip = sweep(circle(d=rod), path, r=bend)

# The corners shrink as much as the sides move in: their centres stay.
foot = loft([(rectangle(26*mm, 20*mm, r=6*mm), 0), (rectangle(18*mm, 12*mm, r=2*mm), foot_h)])
screw = hole(h=16*mm, d=3.5*mm).rotate("x", 180*deg)
ends = [-length/2, length/2]
handle = grip + [foot.move(x=x) for x in ends] - [screw.move(x=x) for x in ends]

part("handle", handle, material="aluminium_6061")
expect(handle.bbox.size.z, approx(reach + rod/2, abs=0.001*mm), "height")
run = 2*(reach - foot_h - bend) + (length - 2*bend) + PI*bend
expect(grip.volume, approx(PI/4*rod*rod*(run + foot_h), rel=0.000001), "rod")
