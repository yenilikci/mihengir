ball = sphere(d=10)
dents = []
for d in (-17, 17):
    dents += [ball.move(x=d), ball.move(y=d), ball.move(z=d)]
part("cube", box(30, 30, 30) - dents)
