shelves = param("shelves", 3, min=1, max=8)
t = 18*mm
case = box(600, 250, 900) - box(600*mm - 2*t, 252, 900*mm - 2*t)
space = (900*mm - 2*t - shelves*t)/(shelves + 1)
boards = []
for i in range(shelves):
    z = -450*mm + t + space + i*(space + t) + t/2
    boards.append(box(590, 250, t).move(z=z))
part("bookcase", case + boards)
