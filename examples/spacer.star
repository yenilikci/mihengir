# A round spacer with a through bore.
PI = 3.141592653589793

od = param("od", 20*mm, min=12*mm, max=40*mm)
bore = param("bore", 8*mm, min=3*mm, max=10*mm)
height = param("height", 15*mm, min=2*mm, max=60*mm)

spacer = cylinder(h=height, d=od) - cylinder(h=height + 2*mm, d=bore)

part("spacer", spacer, material="brass_c36000")
expect(spacer.volume, approx(PI/4*(od*od - bore*bore)*height, rel=0.000001), "volume")
expect(spacer.bbox.size.z, approx(height, abs=0.001*mm), "height")
