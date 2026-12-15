block = box(100, 40, 30)
pipe = cylinder(h=42, d=30).rotate("x", 90).move(z=15)
holes = [cylinder(h=32, d=6).move(x=x) for x in (-38, 38)]
part("saddle", block - pipe - holes)
