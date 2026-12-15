ball = sphere(d=40)
bar = cylinder(h=100, d=14).rotate("y", 90)
part("dumbbell", bar + [ball.move(x=-50), ball.move(x=50)])
