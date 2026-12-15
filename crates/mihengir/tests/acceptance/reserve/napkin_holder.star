plate = box(120, 60, 8)
wall = box(120, 6, 70).next_to(plate, "+z")
part("holder", plate + [wall.align(plate, y="min"), wall.align(plate, y="max")])
