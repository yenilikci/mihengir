# A pulley for a flat belt: a rim, a thin web with holes, and a hub.
PI = 3.141592653589793

rim_d = param("rim_d", 90*mm, min=80*mm, max=160*mm)
belt_w = param("belt_w", 20*mm, min=12*mm, max=40*mm)
bore = param("bore", 10*mm, min=5*mm, max=14*mm)
holes = param("holes", 5, min=3, max=6)

rim_t, web_t, hub_d, hub_h = 5*mm, 6*mm, 24*mm, 45*mm
hole_d, hole_circle = 12*mm, 46*mm
inner_d = rim_d - 2*rim_t

rim = cylinder(h=belt_w, d=rim_d) - cylinder(h=belt_w + 2*mm, d=inner_d)
# The web reaches 1 mm into the rim.
web = cylinder(h=web_t, d=inner_d + 2*mm)
hub = cylinder(h=hub_h, d=hub_d)
hole = cylinder(h=web_t + 2*mm, d=hole_d).move(x=hole_circle/2)
cuts = [hole.rotate("z", i*360*deg/holes) for i in range(holes)]
pulley = union([rim, web, hub]) - cylinder(h=hub_h + 2*mm, d=bore) - cuts

part("pulley", pulley, material="aluminium_6061")
rim_v = (rim_d*rim_d - inner_d*inner_d)*belt_w
web_v = (inner_d*inner_d - hub_d*hub_d - holes*hole_d*hole_d)*web_t
hub_v = (hub_d*hub_d - bore*bore)*hub_h
expect(pulley.volume, approx(PI/4*(rim_v + web_v + hub_v), rel=0.000001), "volume")
expect(pulley.center_of_mass.z, approx(0*mm, abs=0.001*mm), "symmetric")
