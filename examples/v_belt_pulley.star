# A pulley for V-belts: one half of its section, revolved, with a keyway in the bore.
PI = 3.141592653589793

rim_d = param("rim_d", 80*mm, min=60*mm, max=140*mm)
bore = param("bore", 14*mm, min=10*mm, max=22*mm)
grooves = param("grooves", 2, min=1, max=4)

PITCH, DEPTH = 12*mm, 8*mm
KEY_W, KEY_T = 5*mm, 2*mm

rim, width = rim_d/2, grooves*PITCH + 2*mm
root = rim - DEPTH

# In the sketch, x is the distance from the axis and y the height. A groove is
# 10 mm wide at the rim and 4 mm at the root.
middles = [(i - (grooves - 1)/2)*PITCH for i in range(grooves)]
section = [(bore/2, -width/2), (rim, -width/2)]
for y in middles:
    section += [(rim, y - 5*mm), (root, y - 2*mm), (root, y + 2*mm), (rim, y + 5*mm)]
section += [(rim, width/2), (bore/2, width/2)]

wheel = revolve(outline(section))
reach = bore/2 + KEY_T
keyway = box(reach, KEY_W, width + 2*mm).move(x=reach/2)
pulley = wheel - keyway

part("pulley", pulley, material="aluminium_6061")
cone_v = PI/3*3*mm*(rim*rim + rim*root + root*root)
groove_v = PI*rim*rim*10*mm - 2*cone_v - PI*root*root*4*mm
expect(
    wheel.volume,
    approx(PI/4*(rim_d*rim_d - bore*bore)*width - grooves*groove_v, rel=0.000001),
    "volume of the wheel",
)
expect(pulley.bbox.size.z, approx(width, abs=0.001*mm), "width")
