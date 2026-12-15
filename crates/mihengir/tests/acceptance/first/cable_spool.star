PI = 3.14159265
core = cylinder(h=50, d=30)
flange = cylinder(h=4, d=80)
spool = core + [flange.next_to(core, "+z"), flange.next_to(core, "-z")] - cylinder(h=60, d=10)
part("spool", spool)
expect(spool.volume, approx(PI*(2*40*40*4 + 15*15*50 - 5*5*58)*mm3, rel=0.001))
