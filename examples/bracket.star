# An angle bracket with two screw holes.
width = param("width", 40*mm, min=30*mm, max=120*mm)
t = param("t", 4*mm, min=2*mm, max=10*mm)

base = box(width, 20*mm, t)
wall = box(t, 20*mm, 25*mm).move(x=(t - width)/2, z=(25*mm - t)/2)
holes = [cylinder(h=t + 2*mm, d=5.5*mm).move(x=x) for x in (-8*mm, 12*mm)]
bracket = base + wall - holes

part("bracket", bracket, material="aluminium_6061")
expect(bracket.volume, approx(4.69*cm3, rel=0.01), "volume")
expect(bracket.center_of_mass.y, approx(0*mm, abs=0.001*mm), "symmetric")
