# A mounting plate with a countersunk screw hole in each corner.
PI = 3.141592653589793

x = param("x", 80*mm, min=40*mm, max=200*mm)
y = param("y", 50*mm, min=40*mm, max=200*mm)
t = param("t", 6*mm, min=4*mm, max=20*mm)

# A countersunk M5 screw: the head is a cone with an angle of 90 degrees.
hole_d, head_d, margin = 5.5*mm, 11*mm, 10*mm
sink_h = (head_d - hole_d)/2

# The cone goes on for 1 mm above the plate. It starts inside the hole.
over = 1*mm
tip = 1*mm
sink = cone(h=sink_h + over + tip, r1=hole_d/2 - tip, r2=head_d/2 + over)
sink = sink.move(z=t/2 + over - (sink_h + over + tip)/2)
drill = cylinder(h=t + 2*mm, d=hole_d)

plate = box(x, y, t)
cuts = []
for sx in (-1, 1):
    for sy in (-1, 1):
        for tool in (drill, sink):
            cuts.append(tool.move(x=sx*(x/2 - margin), y=sy*(y/2 - margin)))
plate = plate - cuts

part("plate", plate, material="stainless_steel_304")
a, b = head_d/2, hole_d/2
one = PI*b*b*(t - sink_h) + PI/3*sink_h*(a*a + a*b + b*b)
expect(plate.volume, approx(x*y*t - 4*one, rel=0.000001), "volume")
