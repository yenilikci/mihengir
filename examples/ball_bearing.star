# A ball bearing: two rings with round grooves, and the balls between them.
PI = 3.141592653589793

balls = param("balls", 8, min=6, max=11)

bore_r, outer_r, width = 10*mm, 23.5*mm, 14*mm
ball_d = 8*mm
pitch_r = (bore_r + outer_r)/2
half_gap = 2.75*mm
slack = 0.1*mm

def ring(r1, r2):
    return cylinder(h=width, r=r2) - cylinder(h=width + 2*mm, r=r1)

track = torus(pitch_r, ball_d/2 + slack)
inner = ring(bore_r, pitch_r - half_gap) - track
outer = ring(pitch_r + half_gap, outer_r) - track
ball = sphere(d=ball_d).move(x=pitch_r)
ball_set = union([ball.rotate("z", i*360*deg/balls) for i in range(balls)])

part("inner_ring", inner, material="stainless_steel_304")
part("outer_ring", outer, material="stainless_steel_304")
part("balls", ball_set, material="stainless_steel_304")
expect((ball_set & (inner + outer)).volume, 0*mm3, "the balls have room")
expect(ball_set.volume, approx(balls*PI/6*ball_d*ball_d*ball_d, rel=0.000001), "separate balls")
