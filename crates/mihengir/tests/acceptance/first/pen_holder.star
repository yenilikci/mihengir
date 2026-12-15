block = box(80, 50, 60)
hole = cylinder(h=46, d=12).align(block, z="max").move(z=1)
part("pen_holder", block - [hole.move(x=25*i, y=12*j) for i in (-1, 0, 1) for j in (-1, 1)])
