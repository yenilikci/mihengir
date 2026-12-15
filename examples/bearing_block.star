# A bearing block with a seat, a shoulder for the bearing, and four bolt holes.
PI = 3.141592653589793

seat_d = param("seat_d", 26*mm, min=22*mm, max=35*mm)
seat_l = param("seat_l", 8*mm, min=5*mm, max=20*mm)
axis_h = param("axis_h", 32*mm, min=30*mm, max=60*mm)

depth, foot_h, shoulder_d, bolt_d = 40*mm, 12*mm, 20*mm, 6.6*mm

foot = box(100*mm, depth, foot_h).move(z=foot_h/2)
housing = box(50*mm, depth, axis_h + 25*mm - foot_h).next_to(foot, "+z")
body = foot + housing

# The seat opens at the front, the smaller bore goes through.
seat = cylinder(h=seat_l + 1*mm, d=seat_d).rotate("x", 90*deg)
seat = seat.align(body, y="min").move(y=-1*mm, z=axis_h)
bore = cylinder(h=depth + 2*mm, d=shoulder_d).rotate("x", 90*deg).move(z=axis_h)
bolt = cylinder(h=foot_h + 2*mm, d=bolt_d).move(z=foot_h/2)
bolts = [bolt.move(x=x, y=y) for x in (-38*mm, 38*mm) for y in (-12*mm, 12*mm)]
block = body - [seat, bore] - bolts

part("bearing_block", block, material="aluminium_6061")
solid = 100*mm*depth*foot_h + 50*mm*depth*(axis_h + 25*mm - foot_h)
holes = seat_d*seat_d*seat_l + shoulder_d*shoulder_d*(depth - seat_l) + 4*bolt_d*bolt_d*foot_h
expect(block.volume, approx(solid - PI/4*holes, rel=0.000001), "volume")
expect(block.bbox.max.z - axis_h, approx(25*mm, abs=0.001*mm), "wall above the axis")
