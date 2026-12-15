notch = cylinder(h=12, d=8).move(x=30)
cuts = [notch.rotate("z", i*30) for i in range(12)]
part("disc", cylinder(h=10, d=60) - cylinder(h=12, d=10) - cuts)
