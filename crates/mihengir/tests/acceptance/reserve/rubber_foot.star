foot = cone(h=12, r1=10, r2=15)
head = cylinder(h=6, d=9).align(foot, z="min").move(z=-1)
part("foot", foot - cylinder(h=14, d=4) - head)
