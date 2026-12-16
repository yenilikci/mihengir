# Cheat sheet

A model is a script in Starlark: Python without `import`, `class`, `while`, `try` and `**`. `def`, comprehensions, and `for` and `if` at the top level work; calls can be nested 64 deep. There is no `pi`, `sqrt`, `sin` or `cos`. f-strings take plain names only: `f"{x}"`.

```python
width = param("width", 40*mm, min=30*mm, max=120*mm)
t = 4*mm

base = box(width, 20*mm, t)
wall = box(t, 20*mm, 25*mm).align(base, x="min", z="min")
holes = [cylinder(h=t + 2*mm, d=5.5*mm).move(x=x) for x in (-8*mm, 12*mm)]
bracket = base + wall - holes

part("bracket", bracket, material="aluminium_6061")
holes_volume = 2 * 3.14159 * (2.75*mm) * (2.75*mm) * t
expect(bracket.volume, approx(20*mm * t * (width + 25*mm - t) - holes_volume, rel=0.001))
```

## Rules

- Units: `mm`, `cm`, `m`, `inch`, `deg`, `rad`, `mm2`, `cm2`, `mm3`, `cm3`. Write `5*mm`, `45*deg`. A bare number is in mm or degrees where a builtin takes a length or an angle. `param`, `approx` and `expect` take it as a plain number, so give them the unit: `param("w", 40*mm)`.
- Quantities calculate: `mm*mm` is an area, `mm/mm` a number, `360*deg/6` an angle. Adding or comparing a quantity and a bare number is an error: write `x + 1*mm`, `x > 0*mm`. `//` and `%` refuse quantities; a count is `int(w / pitch)`.
- Do not name a variable like a builtin: after `box = …`, `box(…)` no longer works.
- `a + b` unites solids, `a - b` cuts, `a & b` intersects. `a + [b, c]` and `a - [b, c]` take a list, which is faster than a loop.
- Solids never change: `s.move(…)` returns a new one. Below, `s` is any solid. `rotate` turns about the world axes through the origin, so rotate first, then move: `cylinder(h=9*mm, d=3*mm).rotate("x", 90*deg).move(z=5*mm)`.
- There is no fillet, chamfer, sweep, mirror, scale or face selection yet, and no `sum` or `round`.
- Every primitive is centred on the origin in x, y and z: `box(10, 10, 4)` reaches from z = -2 to z = 2. So is an extrusion in z; in x and y it lies where its sketch does. A revolved solid is not centred: it has the heights of its sketch.
- A sketch is flat and no solid: only `extrude` and `revolve` take it. `sketch - hole` and `sketch - [a, b]` cut sketches out of it, which must lie inside without touching an edge or each other. Sketches cannot be added: draw one outline, or add the solids.
- Put one solid on or beside another without arithmetic: `lid.next_to(base, "+z")` moves the lid up or down onto the base, `rib.align(base, x="min")` makes their left faces flush. Place solids before you cut them; both measure their solids, which takes time for complex ones.
- A cutting tool should reach past the faces it goes through, by 1 mm for example.
- End with at least one `part`. Names of parts and of parameters must be unique. A failed `expect` is reported and the script goes on. Expect only values that you can calculate.
- Compare measured values with `expect(x, approx(…))`, never `x == approx(…)`. Near zero use `abs`; `rel` of zero allows nothing. `expect((a & b).volume, 0*mm3)` checks that two solids do not overlap; between curved ones it can miss a few hundredths of a millimetre.

## Functions

- `box(x, y, z)`: A box with these side lengths, centred on the origin. `box(40*mm, 20*mm, 4*mm)`
- `cylinder(h, r=None, d=None)`: A cylinder along z, centred on the origin. Give the radius `r` or the diameter `d`. `cylinder(h=10*mm, d=5.5*mm)`
- `cone(h, r1, r2=0)`: A cone along z, centred on the origin, with radius `r1` at the bottom and `r2` at the top. The radii must differ; one may be 0. `cone(h=10*mm, r1=8*mm, r2=3*mm)`
- `sphere(r=None, d=None)`: A ball centred on the origin. Give the radius `r` or the diameter `d`. `sphere(r=8*mm)`
- `torus(major_radius, minor_radius)`: A ring about z, centred on the origin. `major_radius` is the radius of the ring, `minor_radius` the smaller one of its tube. `torus(major_radius=20*mm, minor_radius=3*mm)`
- `outline(path)`: A sketch with straight lines from point `(x, y)` to point and back to the first. An `arc` in the list is round. `outline([(0, 0), (20*mm, 0), arc((0, 20*mm), center=(0, 0))])`
- `arc(end, through=None, center=None)`: Only in `outline`: an arc from the point before it to `end`. Give a point on it, `through`, or its `center` if it is less than half a turn. `outline([(-5*mm, 0), (5*mm, 0), arc((-5*mm, 0), through=(0, 5*mm))])`
- `circle(r=None, d=None)`: A circle, by its radius `r` or diameter `d`. `circle(d=5.5*mm)`
- `rectangle(x, y, r=0)`: A rectangle with these side lengths, and corners of radius `r`. `rectangle(40*mm, 20*mm, r=3*mm)`
- `regular_polygon(sides, r=None, d=None, flats=None)`: A polygon with equal sides and a corner on +x. Give the radius `r` or diameter `d` of the circle through its corners, or the width across `flats` if `sides` is even. `regular_polygon(6, flats=10*mm)`
- `slot(x, y)`: A slot with these overall sizes, whose short ends are half circles. `slot(20*mm, 5*mm)`
- `extrude(sketch, h)`: The solid with the sketch as its section and height `h` along z, centred on z = 0. `extrude(rectangle(40*mm, 20*mm) - circle(d=8*mm), 4*mm)`
- `revolve(sketch, angle=360)`: The solid that the sketch sweeps around the z axis. Its x is the distance from the axis, never negative, and its y is the height z. A smaller `angle` starts at +x and goes counterclockwise. `revolve(outline([(0, 0), (9*mm, 0), (4*mm, 20*mm), (0, 20*mm)]))`
- `union(solids)`: One solid from a list with at least one. `union([sphere(r=3*mm).move(x=x) for x in (0, 10, 20)])`
- `param(name, default, min=None, max=None)`: A value that can be set from outside by name. The default fixes the unit; a whole number stays whole. `w = param("width", 40*mm, min=20*mm, max=120*mm)`
- `part(name, solid, material=None)`: Names a solid as a result of the script. The material is free text. `part("bracket", s, material="aluminium_6061")`
- `expect(actual, expected=None, message=None)`: Reports an error if `actual` is not true, or not equal to `expected`. Compare measured values with `approx`. A condition may have its message second. `expect(s.volume, approx(8*cm3, rel=0.01), "volume")`
- `approx(value, rel=None, abs=None)`: A value with a tolerance: `rel` is a fraction of the value, `abs` a quantity. Give at least one; the larger counts. `expect(s.area, approx(24*cm2, abs=0.1*cm2))`

## Methods of a solid

- `s.move(x=0, y=0, z=0)`: A copy moved by these distances. `s.move(x=10*mm, z=-2*mm)`
- `s.rotate(axis, angle)`: A copy turned about the `"x"`, `"y"` or `"z"` axis through the origin, counterclockwise seen from the tip of the axis. A solid away from the axis goes round it, as for a bolt circle. `s.rotate("x", 90*deg)`
- `s.next_to(other, side, gap=0)`: A copy moved along one axis until it touches `other` on this side of it; `"+z"` is on top. The other two coordinates stay. A negative `gap` makes them overlap. `lid = cylinder(h=3*mm, d=10*mm).next_to(s, "+z")`
- `s.align(other, x=None, y=None, z=None)`: A copy moved so that the same side of both boxes, `"min"`, `"center"` or `"max"`, has the same coordinate, for each axis given. `rib = box(2*mm, 20*mm, 9*mm).align(s, x="min", z="min")`

## Attributes of a solid

- `s.bbox`: The box around the solid along the axes: `.min`, `.max`, `.center` and `.size`, each with `.x`, `.y` and `.z`. `expect(s.bbox.size.x, approx(20*mm, abs=0.01*mm))`
- `s.volume`: The volume. `expect(s.volume > 1*cm3)`
- `s.area`: The area of the surface. `expect(s.area < 100*cm2)`
- `s.center_of_mass`: The centre of mass, for a uniform density. `expect(s.center_of_mass.x, approx(0*mm, abs=0.01*mm))`

## Methods of a sketch

- `sketch.move(x=0, y=0)`: A copy moved by these distances. `circle(d=4*mm).move(x=10*mm)`

Standard functions: `None`, `True`, `False`, `abs`, `all`, `any`, `bool`, `bytes`, `chr`, `dict`, `dir`, `enumerate`, `fail`, `float`, `getattr`, `hasattr`, `hash`, `int`, `len`, `list`, `max`, `min`, `ord`, `print`, `range`, `repr`, `reversed`, `sorted`, `str`, `tuple`, `type`, `zip`.
