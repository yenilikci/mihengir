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
- `a + b` unites solids, `a - b` cuts, `a & b` intersects. `a + [b, c]` and `a - [b, c]` take a list, faster than a loop.
- Solids are immutable. `s` denotes a solid. `rotate` turns about the world axes through the origin, so rotate first, then move: `cylinder(h=9*mm, d=3*mm).rotate("x", 90*deg).move(z=5*mm)`.
- There is no fillet, chamfer, or scale yet, and no `sum` or `round`.
- Every primitive is centred on the origin: `box(10, 10, 4)` reaches from z = -2 to z = 2. So is an extrusion in z; in x and y it lies where its sketch does. `revolve`, `sweep`, `loft` and `hole` are not centred.
- A sketch is flat and no solid: only `extrude`, `revolve`, `sweep` and `loft` take it. `sketch - hole` and `sketch - [a, b]` cut sketches out of it, which must lie inside without touching an edge or each other. Sketches cannot be added: draw one outline, or add the solids.
- Place solids with `next_to` and `align`, not by arithmetic, and before you cut them: both measure their solids, which takes time for complex ones.
- A cutting tool should reach past the faces it goes through, by 1 mm for example. Only the opening of a `hole` may be flush.
- End with at least one `part`. Names of parts and of parameters must be unique. A failed `expect` is reported and the script goes on. Expect only values that you can calculate.
- Compare measured values with `expect(x, approx(…))`, never `x == approx(…)`. Near zero use `abs`; `rel` of zero allows nothing. `expect((a & b).volume, 0*mm3)` checks that two solids do not overlap; between curved ones it can miss a few hundredths of a millimetre.

## Functions

- `box(x, y, z)`: A centred box with these side lengths. `box(40*mm, 20*mm, 4*mm)`
- `cylinder(h, r=None, d=None)`: A centred cylinder along z, by its radius `r` or diameter `d`. `cylinder(h=10*mm, d=5.5*mm)`
- `cone(h, r1, r2=0)`: A centred cone along z with radius `r1` at the bottom and `r2` at the top. They must differ; one may be 0. `cone(h=10*mm, r1=8*mm, r2=3*mm)`
- `sphere(r=None, d=None)`: A centred ball, by its radius `r` or diameter `d`. `sphere(r=8*mm)`
- `torus(major_radius, minor_radius)`: A centred ring about z. `minor_radius` is the one of its tube, the smaller. `torus(20*mm, 3*mm)`
- `thread(d, pitch, depth, turns)`: A centred shaft about z with a right-handed trapezoidal ridge. `d` measures across the crests and `depth` is radial. Height is `(turns + 1) * pitch` for 1 to 256 whole turns. The crest is a quarter pitch wide and the root of the tooth half a pitch. Use `.mirror('x')` for a left-hand thread. Booleans with another nonempty solid return `E_BOOLEAN_UNVERIFIED`. `thread(d=10*mm, pitch=1.5*mm, depth=0.8*mm, turns=6)`
- `outline(path)`: Straight lines from point `(x, y)` to point and back to the first. An `arc` in the list is round. `outline([(0, 0), (20*mm, 0), (0, 10*mm)])`
- `arc(end, through=None, center=None)`: Only in `outline`: an arc from the point before it to `end`. Give a point on it, `through`, or its `center` if it is less than half a turn. `outline([(-5, 0), (5, 0), arc((-5, 0), through=(0, 5))])`
- `circle(r=None, d=None)`: A circle, by its radius `r` or diameter `d`. `circle(d=5.5*mm)`
- `rectangle(x, y, r=0)`: A rectangle with these side lengths, and corners of radius `r`. `rectangle(40*mm, 20*mm, r=3*mm)`
- `regular_polygon(sides, r=None, d=None, flats=None)`: Equal sides and a corner on +x. Give the radius `r` or diameter `d` of the circle through the corners, or the width across `flats` if `sides` is even. `regular_polygon(6, flats=10*mm)`
- `slot(x, y)`: A slot of this overall size, with half circles as its short ends. `slot(20*mm, 5*mm)`
- `text_outlines(text, size)`: Chakra Petch Regular, one sketch per island with its holes. Baseline at (0, 0), advance along +x, one em = size. Use 1 to 256 printable ASCII or Turkish characters, including spaces. Blank lines and touching outlines fail. `text_outlines("O8", size=10*mm)`
- `extrude(sketch, h)`: The solid with this section and height `h` along z, centred on z = 0. `extrude(rectangle(40*mm, 20*mm) - circle(d=8*mm), 4*mm)`
- `revolve(sketch, angle=360)`: The solid that the sketch sweeps around the z axis. Its x is the distance from the axis, never negative, and its y is the height z. A smaller `angle` starts at +x and goes counterclockwise. `revolve(circle(d=4*mm).move(x=9*mm), 90*deg)`
- `sweep(sketch, path, r=None)`: The sketch moved along straight lines from point to point, with a bend of radius `r` around every corner; a straight path needs no `r`. The origin of the sketch runs on the path, its y points up (to +y where the path starts vertically). The inside of a bend needs room: `r` is measured to the path. `sweep(circle(d=8*mm) - circle(d=6*mm), [(0, 0, 0), (0, 0, 30*mm), (40*mm, 0, 30*mm)], r=10*mm)`
- `loft(sections)`: Joins sketches at rising heights by straight lines: pairs `(sketch, z)`. All need the same sides in the same order; matching lines must be parallel, matching arcs concentric with the same angles. So a circle joins to a circle, not to a square. `loft([(rectangle(30, 20), 0), (rectangle(20, 10), 15*mm)])`
- `hole(h, d, counterbore_d=None, counterbore_h=None, countersink_d=None, countersink_angle=None)`: A tool that cuts a hole from the origin down to z = -h. Move it to the face; a larger `h` goes through. `countersink_angle` is 90 if left out. `s - hole(h=12*mm, d=5*mm, countersink_d=9*mm).align(s, z="max")`
- `union(solids)`: One solid from a list with at least one. `union([s, sphere(r=12*mm)])`
- `param(name, default, min=None, max=None)`: A value that can be set from outside by name. The default fixes the unit; a whole number stays whole. `n = param("holes", 4, min=2, max=12)`
- `part(name, solid, material=None)`: Names a solid as a result of the script. The material is free text. `part("lid", s, material="pla")`
- `expect(actual, expected=None, message=None)`: Reports an error if `actual` is not true, or not equal to `expected`. A condition may have its message second. `expect(s.volume, approx(8*cm3, rel=0.01), "volume")`
- `approx(value, rel=None, abs=None)`: A value with a tolerance: `rel` is a fraction of the value, `abs` a quantity. Give at least one; the larger counts. `expect(s.area, approx(24*cm2, abs=0.1*cm2))`

## Methods of a solid

- `s.move(x=0, y=0, z=0)`: A copy moved by these distances. `s.move(x=10*mm, z=-2*mm)`
- `s.rotate(axis, angle)`: A copy turned about this axis through the origin, counterclockwise seen from its tip. `s.rotate("x", 90*deg)`
- `s.mirror(axis, at=0)`: Only the mirror image, in the plane where this coordinate is `at`. `s + s.mirror("x")`
- `s.linear_pattern(count, x=0, y=0, z=0)`: `s` and copies of it, `count` in all, each moved on by this step, as one solid. `s.linear_pattern(3, x=50*mm).linear_pattern(2, y=30*mm)`
- `s.circular_pattern(count, axis=None, angle=None)`: The same around an axis through the origin, z if left out. `angle` is the step between copies; without it they share a full turn. `s.move(x=60*mm).circular_pattern(6)`
- `s.next_to(other, side, gap=0)`: A copy moved along one axis until it touches `other` on this side of it; `"+z"` is on top. The other two coordinates stay. A negative `gap` makes them overlap. `lid = box(9, 9, 3).next_to(s, "+z")`
- `s.align(other, x=None, y=None, z=None)`: A copy moved so that the same side of both boxes, `"min"`, `"center"` or `"max"`, has the same coordinate, for each axis given. `rib = box(2, 20, 9).align(s, x="min", z="min")`
- `s.face(role)`: One face by source role. Box sides use local +x, -x, +y, -y. `top = s.face('top')`
- `s.faces(type, r=None)`: Faces by surface type. Only cylinders accept a radius filter. `cylinder(4,2).faces(type='cylinder', r=approx(2*mm, rel=0))`
- `s.edges(between)`: Shared edges of distinct faces. Use len for the count. `es = s.edges(between=(s.face('top'), s.face('+x')))`

## Attributes of a solid

- `s.bbox`: The box around it: `.min`, `.max`, `.center` and `.size`, each with `.x`, `.y` and `.z`. `expect(s.bbox.size.x < 21*mm)`
- `s.volume`: The volume. `s.volume`
- `s.area`: The area of the surface. `s.area`
- `s.center_of_mass`: The centre of mass, for a uniform density. `expect(s.center_of_mass.x < 5*mm)`

## Methods of a selection

- `selection.one()`: Require one identifiable face or edge. `s.edges((s.face('top'), s.face('+x'))).one()`

## Methods of a sketch

- `sketch.move(x=0, y=0)`: A copy moved by these distances. `circle(d=4*mm).move(x=10*mm)`

Standard functions: `abs`, `all`, `any`, `bool`, `dict`, `enumerate`, `fail`, `float`, `int`, `len`, `list`, `max`, `min`, `print`, `range`, `reversed`, `sorted`, `str`, `tuple`, `zip`.
