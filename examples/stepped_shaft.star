# A shaft with three diameters and a keyway at one end.
PI = 3.141592653589793

# Diameter and length of each step, from the bottom up.
steps = [(20*mm, 30*mm), (25*mm, 40*mm), (15*mm, 20*mm)]
key_w, key_depth, key_l = 6*mm, 3.5*mm, 20*mm

shaft = None
for d, h in steps:
    step = cylinder(h=h, d=d)
    shaft = step if shaft == None else shaft + step.next_to(shaft, "+z")

plain = PI/4*(20*20*30 + 25*25*40 + 15*15*20)*mm3
expect(shaft.volume, approx(plain, rel=0.000001), "volume without the keyway")

# The cutter reaches 1 mm past the end and well above the shaft.
key = box(key_w, 10*mm, key_l + 1*mm)
key = key.align(shaft, z="min").move(y=10*mm - key_depth + 5*mm, z=-1*mm)
keyed = shaft - key

part("shaft", keyed, material="stainless_steel_316")
expect(keyed.volume < shaft.volume, "the keyway removes material")
expect(keyed.center_of_mass.x, approx(0*mm, abs=0.001*mm), "symmetric")
