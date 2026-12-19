# A trapezoidal ridge on a solid shaft. All dimensions are in millimetres.
PI = 3.141592653589793
d = param("diameter", 10*mm, min=6*mm, max=24*mm)
pitch = param("pitch", 1.5*mm, min=1*mm, max=3*mm)
depth = 0.8*mm
turns = 6
shaft = thread(d=d, pitch=pitch, depth=depth, turns=turns)
part("shaft", shaft)

# Integrate the tooth in an axial section about the shaft axis.
root = d/2 - depth
core = PI*root*root*(turns + 1)*pitch
tooth = 3*pitch*depth/8
ridge = 2*PI*turns*tooth*(root + 4*depth/9)
expect(shaft.volume, approx(core + ridge, rel=0.000001), "shaft volume")
