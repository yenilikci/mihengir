# Builtins

What a script can call, besides the standard functions of Starlark. `s` is any solid and `sketch` any sketch. The [cheat sheet](cheat-sheet.md) has the language on one page.

## `box(x, y, z)`

A centred box with these side lengths. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `x` | length > 0 | required |
| `y` | length > 0 | required |
| `z` | length > 0 | required |

```python
box(40*mm, 20*mm, 4*mm)
```

## `cylinder(h, r=None, d=None)`

A centred cylinder along z, by its radius `r` or diameter `d`. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `h` | length > 0 | required |
| `r` | length > 0 | none |
| `d` | length > 0 | none |

```python
cylinder(h=10*mm, d=5.5*mm)
```

## `cone(h, r1, r2=0)`

A centred cone along z with radius `r1` at the bottom and `r2` at the top. They must differ; one may be 0. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `h` | length > 0 | required |
| `r1` | length | required |
| `r2` | length | 0 |

```python
cone(h=10*mm, r1=8*mm, r2=3*mm)
```

## `sphere(r=None, d=None)`

A centred ball, by its radius `r` or diameter `d`. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `r` | length > 0 | none |
| `d` | length > 0 | none |

```python
sphere(r=8*mm)
```

## `torus(major_radius, minor_radius)`

A centred ring about z. `minor_radius` is the one of its tube, the smaller. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `major_radius` | length > 0 | required |
| `minor_radius` | length > 0 | required |

```python
torus(20*mm, 3*mm)
```

## `thread(d, pitch, depth, turns)`

A centred shaft about z with a right-handed trapezoidal ridge. `d` measures across the crests and `depth` is radial. Height is `(turns + 1) * pitch` for 1 to 256 whole turns. The crest is a quarter pitch wide and the root of the tooth half a pitch. Use `.mirror('x')` for a left-hand thread. Booleans with another nonempty solid return `E_BOOLEAN_UNVERIFIED`. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `d` | length > 0 | required |
| `pitch` | length > 0 | required |
| `depth` | length > 0 | required |
| `turns` | number | required |

```python
thread(d=10*mm, pitch=1.5*mm, depth=0.8*mm, turns=6)
```

## `outline(path)`

Straight lines from point `(x, y)` to point and back to the first. An `arc` in the list is round. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `path` | list of points `(x, y)` and arcs | required |

```python
outline([(0, 0), (20*mm, 0), (0, 10*mm)])
```

## `arc(end, through=None, center=None)`

Only in `outline`: an arc from the point before it to `end`. Give a point on it, `through`, or its `center` if it is less than half a turn. Returns: arc for `outline`.

| Parameter | Takes | Default |
|---|---|---|
| `end` | point `(x, y)` | required |
| `through` | point `(x, y)` | none |
| `center` | point `(x, y)` | none |

```python
outline([(-5, 0), (5, 0), arc((-5, 0), through=(0, 5))])
```

## `circle(r=None, d=None)`

A circle, by its radius `r` or diameter `d`. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `r` | length > 0 | none |
| `d` | length > 0 | none |

```python
circle(d=5.5*mm)
```

## `rectangle(x, y, r=0)`

A rectangle with these side lengths, and corners of radius `r`. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `x` | length > 0 | required |
| `y` | length > 0 | required |
| `r` | length | 0 |

```python
rectangle(40*mm, 20*mm, r=3*mm)
```

## `regular_polygon(sides, r=None, d=None, flats=None)`

Equal sides and a corner on +x. Give the radius `r` or diameter `d` of the circle through the corners, or the width across `flats` if `sides` is even. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `sides` | number | required |
| `r` | length > 0 | none |
| `d` | length > 0 | none |
| `flats` | length > 0 | none |

```python
regular_polygon(6, flats=10*mm)
```

## `slot(x, y)`

A slot of this overall size, with half circles as its short ends. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `x` | length > 0 | required |
| `y` | length > 0 | required |

```python
slot(20*mm, 5*mm)
```

## `text_outlines(text, size)`

Chakra Petch Regular, one sketch per island with its holes. Baseline at (0, 0), advance along +x, one em = size. Use 1 to 256 printable ASCII or Turkish characters, including spaces. Blank lines and touching outlines fail. Returns: list of sketches.

| Parameter | Takes | Default |
|---|---|---|
| `text` | string | required |
| `size` | length > 0 | required |

```python
text_outlines("O8", size=10*mm)
```

## `extrude(sketch, h)`

The solid with this section and height `h` along z, centred on z = 0. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `sketch` | sketch | required |
| `h` | length > 0 | required |

```python
extrude(rectangle(40*mm, 20*mm) - circle(d=8*mm), 4*mm)
```

## `revolve(sketch, angle=360)`

The solid that the sketch sweeps around the z axis. Its x is the distance from the axis, never negative, and its y is the height z. A smaller `angle` starts at +x and goes counterclockwise. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `sketch` | sketch | required |
| `angle` | angle | 360 |

```python
revolve(circle(d=4*mm).move(x=9*mm), 90*deg)
```

## `sweep(sketch, path, r=None)`

The sketch moved along straight lines from point to point, with a bend of radius `r` around every corner; a straight path needs no `r`. The origin of the sketch runs on the path, its y points up (to +y where the path starts vertically). The inside of a bend needs room: `r` is measured to the path. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `sketch` | sketch | required |
| `path` | list of points `(x, y, z)` | required |
| `r` | length > 0 | none |

```python
sweep(circle(d=8*mm) - circle(d=6*mm), [(0, 0, 0), (0, 0, 30*mm), (40*mm, 0, 30*mm)], r=10*mm)
```

## `loft(sections)`

Joins sketches at rising heights by straight lines: pairs `(sketch, z)`. All need the same sides in the same order; matching lines must be parallel, matching arcs concentric with the same angles. So a circle joins to a circle, not to a square. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `sections` | list of pairs `(sketch, z)` | required |

```python
loft([(rectangle(30, 20), 0), (rectangle(20, 10), 15*mm)])
```

## `hole(h, d, counterbore_d=None, counterbore_h=None, countersink_d=None, countersink_angle=None)`

A tool that cuts a hole from the origin down to z = -h. Move it to the face; a larger `h` goes through. `countersink_angle` is 90 if left out. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `h` | length > 0 | required |
| `d` | length > 0 | required |
| `counterbore_d` | length > 0 | none |
| `counterbore_h` | length > 0 | none |
| `countersink_d` | length > 0 | none |
| `countersink_angle` | angle | none |

```python
s - hole(h=12*mm, d=5*mm, countersink_d=9*mm).align(s, z="max")
```

## `sketch.move(x=0, y=0)`

A copy moved by these distances. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `x` | length | 0 |
| `y` | length | 0 |

```python
circle(d=4*mm).move(x=10*mm)
```

## `union(solids)`

One solid from a list with at least one. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `solids` | list of solids | required |

```python
union([s, sphere(r=12*mm)])
```

## `s.move(x=0, y=0, z=0)`

A copy moved by these distances. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `x` | length | 0 |
| `y` | length | 0 |
| `z` | length | 0 |

```python
s.move(x=10*mm, z=-2*mm)
```

## `s.rotate(axis, angle)`

A copy turned about this axis through the origin, counterclockwise seen from its tip. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `axis` | "x" or "y" or "z" | required |
| `angle` | angle | required |

```python
s.rotate("x", 90*deg)
```

## `s.mirror(axis, at=0)`

Only the mirror image, in the plane where this coordinate is `at`. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `axis` | "x" or "y" or "z" | required |
| `at` | length | 0 |

```python
s + s.mirror("x")
```

## `s.linear_pattern(count, x=0, y=0, z=0)`

`s` and copies of it, `count` in all, each moved on by this step, as one solid. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `count` | number | required |
| `x` | length | 0 |
| `y` | length | 0 |
| `z` | length | 0 |

```python
s.linear_pattern(3, x=50*mm).linear_pattern(2, y=30*mm)
```

## `s.circular_pattern(count, axis=None, angle=None)`

The same around an axis through the origin, z if left out. `angle` is the step between copies; without it they share a full turn. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `count` | number | required |
| `axis` | "x" or "y" or "z" | none |
| `angle` | angle | none |

```python
s.move(x=60*mm).circular_pattern(6)
```

## `s.next_to(other, side, gap=0)`

A copy moved along one axis until it touches `other` on this side of it; `"+z"` is on top. The other two coordinates stay. A negative `gap` makes them overlap. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `other` | solid | required |
| `side` | "+x" or "-x" or "+y" or "-y" or "+z" or "-z" | required |
| `gap` | length | 0 |

```python
lid = box(9, 9, 3).next_to(s, "+z")
```

## `s.align(other, x=None, y=None, z=None)`

A copy moved so that the same side of both boxes, `"min"`, `"center"` or `"max"`, has the same coordinate, for each axis given. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `other` | solid | required |
| `x` | "min" or "center" or "max" | none |
| `y` | "min" or "center" or "max" | none |
| `z` | "min" or "center" or "max" | none |

```python
rib = box(2, 20, 9).align(s, x="min", z="min")
```

## `s.face(role)`

One face by source role. Box sides use local +x, -x, +y, -y. Returns: face.

| Parameter | Takes | Default |
|---|---|---|
| `role` | string | required |

```python
top = s.face('top')
```

## `s.faces(type, r=None)`

Faces by surface type. Only cylinders accept a radius filter. Returns: face selection.

| Parameter | Takes | Default |
|---|---|---|
| `type` | "plane" or "cylinder" or "cone" or "sphere" or "torus" or "extrusion" or "revolution" or "screw" | required |
| `r` | positive length with `approx` | none |

```python
cylinder(4,2).faces(type='cylinder', r=approx(2*mm, rel=0))
```

## `s.edges(between)`

Shared edges of distinct faces. Use len for the count. Returns: edge selection.

| Parameter | Takes | Default |
|---|---|---|
| `between` | pair of faces | required |

```python
es = s.edges(between=(s.face('top'), s.face('+x')))
```

## `selection.one()`

Require one identifiable face or edge. Returns: face or edge.

```python
s.edges((s.face('top'), s.face('+x'))).one()
```

## `s.bbox`

The box around it: `.min`, `.max`, `.center` and `.size`, each with `.x`, `.y` and `.z`. Returns: box with the points `.min`, `.max`, `.center` and `.size`.

```python
expect(s.bbox.size.x < 21*mm)
```

## `s.volume`

The volume. Returns: volume.

```python
s.volume
```

## `s.area`

The area of the surface. Returns: area.

```python
s.area
```

## `s.center_of_mass`

The centre of mass, for a uniform density. Returns: point with `.x`, `.y` and `.z`.

```python
expect(s.center_of_mass.x < 5*mm)
```

## `param(name, default, min=None, max=None)`

A value that can be set from outside by name. The default fixes the unit; a whole number stays whole. Returns: quantity or number, like the default.

| Parameter | Takes | Default |
|---|---|---|
| `name` | string | required |
| `default` | number or quantity | required |
| `min` | number or quantity | none |
| `max` | number or quantity | none |

```python
n = param("holes", 4, min=2, max=12)
```

## `part(name, solid, material=None)`

Names a solid as a result of the script. The material is free text. Returns: None.

| Parameter | Takes | Default |
|---|---|---|
| `name` | string | required |
| `solid` | solid | required |
| `material` | string | none |

```python
part("lid", s, material="pla")
```

## `expect(actual, expected=None, message=None)`

Reports an error if `actual` is not true, or not equal to `expected`. A condition may have its message second. Returns: None.

| Parameter | Takes | Default |
|---|---|---|
| `actual` | any value | required |
| `expected` | any value | none |
| `message` | string | none |

```python
expect(s.volume, approx(8*cm3, rel=0.01), "volume")
```

## `approx(value, rel=None, abs=None)`

A value with a tolerance: `rel` is a fraction of the value, `abs` a quantity. Give at least one; the larger counts. Returns: expected value for `expect`.

| Parameter | Takes | Default |
|---|---|---|
| `value` | number or quantity | required |
| `rel` | number | none |
| `abs` | number or quantity | none |

```python
expect(s.area, approx(24*cm2, abs=0.1*cm2))
```
