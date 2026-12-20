# Two raised characters with one and two counters. The em is 1000 units.
size = param("size", 10*mm, min=5*mm, max=40*mm)
letters = text_outlines("O8", size=size)
o = extrude(letters[0], 2*mm)
eight = extrude(letters[1], 2*mm)
part("O", o)
part("eight", eight)
expect(o.volume + eight.volume, approx(301174*(size/1000)*(size/1000)*2*mm, rel=0.000001), "label volume")
