# A shaft with three diameters and a keyway at one end.
PI = 3.141592653589793

shoulder_d = param("shoulder_d", 25*mm, min=22*mm, max=60*mm)
shoulder_l = param("shoulder_l", 40*mm, min=5*mm, max=150*mm)

# Diameter and length of each step, from the bottom up.
end_d = 20*mm
steps = [(end_d, 30*mm), (shoulder_d, shoulder_l), (15*mm, 20*mm)]
key_w, key_depth, key_l = 6*mm, 3.5*mm, 20*mm

shaft, plain = None, 0*mm3
for d, h in steps:
    step = cylinder(h=h, d=d)
    shaft = step if shaft == None else shaft + step.next_to(shaft, "+z")
    plain += PI/4*d*d*h
expect(shaft.volume, approx(plain, rel=0.000001), "volume without the keyway")

# The cutter reaches 1 mm past the end and well above the shaft.
key = box(key_w, 10*mm, key_l + 1*mm)
key = key.align(shaft, z="min").move(y=end_d/2 - key_depth + 5*mm, z=-1*mm)
keyed = shaft - key

part("shaft", keyed, material="stainless_steel_316")
# The keyway is less deep at its sides, because the shaft is round.
mean_depth = key_depth - key_w*key_w/(12*end_d)
removed = key_w*mean_depth*key_l
expect(shaft.volume - keyed.volume, approx(removed, rel=0.002), "volume of the keyway")
expect(keyed.center_of_mass.x, approx(0*mm, abs=0.001*mm), "symmetric")
