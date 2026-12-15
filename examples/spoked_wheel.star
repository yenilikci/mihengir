# A spoked wheel with a flat rim, flat spokes, and a hub.
PI = 3.141592653589793

spokes = param("spokes", 5, min=3, max=8)
rim_r = param("rim_r", 60*mm, min=45*mm, max=120*mm)

rim_t, rim_w = 6*mm, 16*mm
hub_r, hub_w, bore = 14*mm, 24*mm, 10*mm
spoke_w, spoke_t = 8*mm, 5*mm

rim = cylinder(h=rim_w, r=rim_r) - cylinder(h=rim_w + 2*mm, r=rim_r - rim_t)
hub = cylinder(h=hub_w, r=hub_r)
# A spoke starts inside the hub and ends inside the rim.
length = rim_r - rim_t/2 - hub_r/2
spoke = box(length, spoke_w, spoke_t).move(x=hub_r/2 + length/2)
wheel = union([rim, hub] + [spoke.rotate("z", i*360*deg/spokes) for i in range(spokes)])
wheel = wheel - cylinder(h=hub_w + 2*mm, d=bore)

part("wheel", wheel, material="abs")
expect(wheel.center_of_mass.x, approx(0*mm, abs=0.001*mm), "balanced")
expect(wheel.bbox.size.z, approx(hub_w, abs=0.001*mm), "width")
rings = PI*(2*rim_r - rim_t)*rim_t*rim_w + PI*(hub_r*hub_r - bore*bore/4)*hub_w
gap = rim_r - rim_t - hub_r
expect(wheel.volume > rings + spokes*gap*spoke_w*spoke_t, "more than rim, hub and gaps")
