a = sphere(r=30)
b = sphere(r=22).next_to(a, "+z", gap=-5)
c = sphere(r=15).next_to(b, "+z", gap=-5)
part("snowman", union([a, b, c]))
