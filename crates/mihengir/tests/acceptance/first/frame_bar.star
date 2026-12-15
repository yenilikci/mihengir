bar = box(100, 20, 20)
# One face of the cutter goes through the origin before it is turned.
cutter = box(60, 120, 30).move(x=30)
right = cutter.rotate("z", 45).move(x=50, y=-10)
left = cutter.rotate("z", 135).move(x=-50, y=-10)
part("frame_bar", bar - [right, left])
