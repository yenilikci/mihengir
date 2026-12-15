# A pipe flange with a hub and a bolt circle.
PI = 3.141592653589793

bolts = param("bolts", 6, min=3, max=12)
bore = param("bore", 20*mm, min=8*mm, max=30*mm)

disc_d, disc_h = 80*mm, 10*mm
hub_d, hub_h = 40*mm, 25*mm
bolt_d, bolt_circle = 9*mm, 60*mm

disc = cylinder(h=disc_h, d=disc_d)
hub = cylinder(h=hub_h, d=hub_d).next_to(disc, "+z")
hole = cylinder(h=disc_h + 2*mm, d=bolt_d).move(x=bolt_circle/2)
holes = [hole.rotate("z", i*360*deg/bolts) for i in range(bolts)]
flange = disc + hub - cylinder(h=100*mm, d=bore) - holes

part("flange", flange, material="stainless_steel_304")
full = disc_d*disc_d*disc_h + hub_d*hub_d*hub_h
cut = bore*bore*(disc_h + hub_h) + bolts*bolt_d*bolt_d*disc_h
expect(flange.volume, approx(PI/4*(full - cut), rel=0.000001), "volume")
expect(flange.center_of_mass.x, approx(0*mm, abs=0.001*mm), "balanced")
