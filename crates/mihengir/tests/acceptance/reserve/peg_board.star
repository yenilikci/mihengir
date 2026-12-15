pegs = param("pegs", 5, min=1, max=5)
board = box(130, 80, 10)
peg = cylinder(h=30, d=8).move(z=15)
all_pegs = [peg.move(x=(i - (pegs - 1)/2)*22, y=j*22) for i in range(pegs) for j in (-1, 0, 1)]
part("board", board + all_pegs)
