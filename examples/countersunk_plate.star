# A mounting plate with a countersunk screw hole in each corner.
PI = 3.141592653589793

x = param("x", 80*mm, min=40*mm, max=200*mm)
y = param("y", 50*mm, min=40*mm, max=200*mm)
t = param("t", 6*mm, min=4*mm, max=20*mm)

# For a countersunk M5 screw, whose head is a cone with an angle of 90 degrees.
# The hole opens at the top of the plate and goes 1 mm past its bottom.
hole_d, head_d, margin = 5.5*mm, 11*mm, 10*mm
screw = hole(h=t + 1*mm, d=hole_d, countersink_d=head_d).move(z=t/2)

corner = screw.move(x=margin - x/2, y=margin - y/2)
holes = corner.linear_pattern(2, x=x - 2*margin).linear_pattern(2, y=y - 2*margin)
plate = box(x, y, t) - holes

part("plate", plate, material="stainless_steel_304")
a, b = head_d/2, hole_d/2
sink_h = a - b
one = PI*b*b*(t - sink_h) + PI/3*sink_h*(a*a + a*b + b*b)
expect(plate.volume, approx(x*y*t - 4*one, rel=0.000001), "volume")
