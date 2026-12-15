# An enclosure with a lid whose lip fits inside the walls.
x = param("x", 100*mm, min=40*mm, max=200*mm)
y = param("y", 60*mm, min=40*mm, max=120*mm)
height = param("height", 30*mm, min=12*mm, max=80*mm)
wall = param("wall", 2.5*mm, min=1.2*mm, max=5*mm)
# How far the lid is lifted, to look inside.
lift = param("lift", 0*mm, min=0*mm, max=50*mm)
play = 0.2*mm
lip_h = 3*mm

outer = box(x, y, height)
cavity = box(x - 2*wall, y - 2*wall, height).move(z=wall)
base = outer - cavity

plate = box(x, y, wall).next_to(base, "+z", gap=lift)
lip = box(x - 2*wall - 2*play, y - 2*wall - 2*play, lip_h).next_to(plate, "-z")
lid = plate + lip

part("base", base, material="abs")
part("lid", lid, material="abs")
expect((base & lid).volume, 0*mm3, "the lid does not cut into the base")
expect(base.volume, approx(x*y*height - (x - 2*wall)*(y - 2*wall)*(height - wall), rel=0.000001))
expect(lid.bbox.max.z - base.bbox.min.z, approx(height + lift + wall, abs=0.001*mm), "height")
