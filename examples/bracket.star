# An angle bracket with two screw holes.
PI = 3.141592653589793

width = param("width", 40*mm, min=30*mm, max=120*mm)
t = param("t", 4*mm, min=2*mm, max=6*mm)
d = 5.5*mm

base = box(width, 20*mm, t)
wall = box(t, 20*mm, 25*mm).align(base, x="min", z="min")
holes = [cylinder(h=t + 2*mm, d=d).move(x=x) for x in (t + 8*mm - width/2, width/2 - 8*mm)]
bracket = base + wall - holes
corner = bracket.edges(between=(base.face("top"), wall.face("+x"))).one()
expect(len(bracket.faces(type="cylinder", r=approx(d/2, rel=0))) == 2)

part("bracket", bracket, material="aluminium_6061")
volume = width*20*mm*t + t*20*mm*(25*mm - t) - PI/2*d*d*t
expect(bracket.volume, approx(volume, rel=0.000001), "volume")
expect(bracket.center_of_mass.y, approx(0*mm, abs=0.001*mm), "symmetric")
