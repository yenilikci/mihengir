# A tray with a grid of pockets for small parts.
rows = param("rows", 3, min=1, max=5)
columns = param("columns", 4, min=1, max=6)
pocket = param("pocket", 24*mm, min=10*mm, max=40*mm)

wall, floor, depth = 2*mm, 1.6*mm, 15*mm
pitch = pocket + wall
x, y = columns*pitch + wall, rows*pitch + wall

tray = box(x, y, floor + depth)
cut = box(pocket, pocket, depth + 1*mm).align(tray, x="min", y="min", z="max")
pockets = []
for i in range(columns):
    for j in range(rows):
        pockets.append(cut.move(x=wall + i*pitch, y=wall + j*pitch, z=1*mm))
tray = tray - pockets

part("tray", tray, material="petg")
volume = x*y*(floor + depth) - rows*columns*pocket*pocket*depth
expect(tray.volume, approx(volume, rel=0.000001), "volume")
expect(tray.bbox.size.x < 300*mm and tray.bbox.size.y < 300*mm, "fits on the printer")
