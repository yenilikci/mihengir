steps, run, rise, width = 5, 30*mm, 20*mm, 80*mm
blocks = []
for i in range(steps):
    h = (i + 1)*rise
    blocks.append(box(run, width, h).move(x=i*run, z=h/2))
part("staircase", union(blocks))
