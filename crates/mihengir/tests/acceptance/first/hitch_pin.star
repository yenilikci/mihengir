shank = cylinder(h=60, d=20)
head = cylinder(h=5, d=30).next_to(shank, "-z")
hole = cylinder(h=30, d=6).rotate("x", 90).move(z=30 - 8)
part("hitch_pin", shank + head - hole)
