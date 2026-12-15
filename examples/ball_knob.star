# A ball knob with a neck and a blind hole for a stud.
PI = 3.141592653589793

d = param("d", 30*mm, min=20*mm, max=50*mm)
hole = param("hole", 6*mm, min=3*mm, max=8*mm)
neck_d = 12*mm
neck_l = d/2 + 7*mm
depth = 15*mm

ball = sphere(d=d)
neck = cylinder(h=neck_l, d=neck_d).move(z=-neck_l/2)
stud = cylinder(h=depth + 1*mm, d=hole)
stud = stud.align(neck, z="min").move(z=-1*mm)
knob = ball + neck - stud

part("knob", knob, material="pom_homopolymer")
expect(knob.bbox.size.z, approx(d + 7*mm, abs=0.001*mm), "height")
expect(knob.volume > PI/6*d*d*d, "more than the ball")
