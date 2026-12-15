# A plant pot: a tapered wall, a flat floor, and drain holes.
PI = 3.141592653589793

top_r = param("top_r", 50*mm, min=40*mm, max=90*mm)
height = param("height", 90*mm, min=50*mm, max=150*mm)
wall = param("wall", 3*mm, min=2*mm, max=5*mm)
drains = param("drains", 4, min=1, max=6)
foot_r, drain_d = 35*mm, 8*mm

def frustum(r1, r2, h):
    return PI/3*h*(r1*r1 + r1*r2 + r2*r2)

# The radius grows by `slope` for each unit of height.
slope = (top_r - foot_r)/height
over = 1*mm
bottom_r = foot_r + slope*wall - wall

outside = cone(h=height, r1=foot_r, r2=top_r)
inside = cone(h=height - wall + over, r1=bottom_r, r2=top_r - wall + slope*over)
inside = inside.align(outside, z="max").move(z=over)
drain = cylinder(h=wall + 2*mm, d=drain_d).align(outside, z="min").move(x=18*mm, z=-1*mm)
pot = outside - inside - [drain.rotate("z", i*360*deg/drains) for i in range(drains)]

part("pot", pot, material="pla")
holes = drains*PI/4*drain_d*drain_d*wall
shell = frustum(foot_r, top_r, height) - frustum(bottom_r, top_r - wall, height - wall)
expect(pot.volume, approx(shell - holes, rel=0.000001), "volume")
