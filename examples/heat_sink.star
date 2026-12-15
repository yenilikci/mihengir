# A heat sink with evenly spaced fins.
fins = param("fins", 8, min=2, max=12)
fin_h = param("fin_h", 20*mm, min=5*mm, max=40*mm)

x, y, base_h = 60*mm, 40*mm, 5*mm
fin_w = 1.5*mm
pitch = (x - fin_w)/(fins - 1)

base = box(x, y, base_h)
fin = box(fin_w, y, fin_h).next_to(base, "+z").align(base, x="min")
sink = union([base] + [fin.move(x=i*pitch) for i in range(fins)])

part("heat_sink", sink, material="aluminium_6061")
expect(sink.volume, approx(x*y*base_h + fins*fin_w*y*fin_h, rel=0.000001), "volume")
area = 2*x*y + 2*(x + y)*base_h + fins*2*(fin_w + y)*fin_h
expect(sink.area, approx(area, rel=0.000001), "surface that gives off heat")
