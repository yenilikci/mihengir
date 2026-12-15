# A small table in inches: a top, a frame of rails, and four legs.
top_x = param("top_x", 24*inch, min=16*inch, max=48*inch)
top_y = param("top_y", 16*inch, min=12*inch, max=30*inch)
height = param("height", 18*inch, min=10*inch, max=30*inch)
top_t, leg_w = 0.75*inch, 1.5*inch
rail_h, rail_t, inset = 2.5*inch, 0.75*inch, 1*inch

top = box(top_x, top_y, top_t)
leg = box(leg_w, leg_w, height - top_t).next_to(top, "-z")
sides = ("min", "max")
legs = []
for sx in sides:
    for sy in sides:
        dx = inset if sx == "min" else -inset
        dy = inset if sy == "min" else -inset
        legs.append(leg.align(top, x=sx, y=sy).move(x=dx, y=dy))
frame = union(legs)

# The rails run from leg to leg, flush with the outside of the legs.
long = box(top_x - 2*inset - 2*leg_w, rail_t, rail_h).next_to(top, "-z")
short = box(rail_t, top_y - 2*inset - 2*leg_w, rail_h).next_to(top, "-z")
rails = [long.align(frame, y=side) for side in sides]
rails += [short.align(frame, x=side) for side in sides]
frame = frame + rails

part("top", top, material="oak")
part("frame", frame, material="oak")
legs_v = 4*leg_w*leg_w*(height - top_t)
rails_v = 2*rail_t*rail_h*(top_x + top_y - 4*inset - 4*leg_w)
expect(frame.volume, approx(legs_v + rails_v, rel=0.000001), "volume of the frame")
expect((top & frame).volume, 0*mm3, "the top lies on the frame")
expect(top.bbox.max.z - frame.bbox.min.z, approx(height, abs=0.001*mm), "height")
