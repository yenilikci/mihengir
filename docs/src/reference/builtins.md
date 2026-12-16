# Builtins

What a script can call, besides the standard functions of Starlark. `s` is any solid and `sketch` any sketch. The [cheat sheet](cheat-sheet.md) has the language on one page.

## `box(x, y, z)`

A box with these side lengths, centred on the origin. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `x` | length > 0 | required |
| `y` | length > 0 | required |
| `z` | length > 0 | required |

```python
box(40*mm, 20*mm, 4*mm)
```

## `cylinder(h, r=None, d=None)`

A cylinder along z, centred on the origin. Give the radius `r` or the diameter `d`. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `h` | length > 0 | required |
| `r` | length > 0 | none |
| `d` | length > 0 | none |

```python
cylinder(h=10*mm, d=5.5*mm)
```

## `cone(h, r1, r2=0)`

A cone along z, centred on the origin, with radius `r1` at the bottom and `r2` at the top. The radii must differ; one may be 0. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `h` | length > 0 | required |
| `r1` | length | required |
| `r2` | length | 0 |

```python
cone(h=10*mm, r1=8*mm, r2=3*mm)
```

## `sphere(r=None, d=None)`

A ball centred on the origin. Give the radius `r` or the diameter `d`. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `r` | length > 0 | none |
| `d` | length > 0 | none |

```python
sphere(r=8*mm)
```

## `torus(major_radius, minor_radius)`

A ring about z, centred on the origin. `major_radius` is the radius of the ring, `minor_radius` the smaller one of its tube. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `major_radius` | length > 0 | required |
| `minor_radius` | length > 0 | required |

```python
torus(major_radius=20*mm, minor_radius=3*mm)
```

## `outline(path)`

A sketch with straight lines from point `(x, y)` to point and back to the first. An `arc` in the list is round. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `path` | list of points `(x, y)` and arcs | required |

```python
outline([(0, 0), (20*mm, 0), arc((0, 20*mm), center=(0, 0))])
```

## `arc(end, through=None, center=None)`

Only in `outline`: an arc from the point before it to `end`. Give a point on it, `through`, or its `center` if it is less than half a turn. Returns: arc for `outline`.

| Parameter | Takes | Default |
|---|---|---|
| `end` | point `(x, y)` | required |
| `through` | point `(x, y)` | none |
| `center` | point `(x, y)` | none |

```python
outline([(-5*mm, 0), (5*mm, 0), arc((-5*mm, 0), through=(0, 5*mm))])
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

A polygon with equal sides and a corner on +x. Give the radius `r` or diameter `d` of the circle through its corners, or the width across `flats` if `sides` is even. Returns: sketch.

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

A slot with these overall sizes, whose short ends are half circles. Returns: sketch.

| Parameter | Takes | Default |
|---|---|---|
| `x` | length > 0 | required |
| `y` | length > 0 | required |

```python
slot(20*mm, 5*mm)
```

## `extrude(sketch, h)`

The solid with the sketch as its section and height `h` along z, centred on z = 0. Returns: solid.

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
revolve(outline([(0, 0), (9*mm, 0), (4*mm, 20*mm), (0, 20*mm)]))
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
union([sphere(r=3*mm).move(x=x) for x in (0, 10, 20)])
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

A copy turned about the `"x"`, `"y"` or `"z"` axis through the origin, counterclockwise seen from the tip of the axis. A solid away from the axis goes round it, as for a bolt circle. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `axis` | "x" or "y" or "z" | required |
| `angle` | angle | required |

```python
s.rotate("x", 90*deg)
```

## `s.next_to(other, side, gap=0)`

A copy moved along one axis until it touches `other` on this side of it; `"+z"` is on top. The other two coordinates stay. A negative `gap` makes them overlap. Returns: solid.

| Parameter | Takes | Default |
|---|---|---|
| `other` | solid | required |
| `side` | "+x" or "-x" or "+y" or "-y" or "+z" or "-z" | required |
| `gap` | length | 0 |

```python
lid = cylinder(h=3*mm, d=10*mm).next_to(s, "+z")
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
rib = box(2*mm, 20*mm, 9*mm).align(s, x="min", z="min")
```

## `s.bbox`

The box around the solid along the axes: `.min`, `.max`, `.center` and `.size`, each with `.x`, `.y` and `.z`. Returns: box with the points `.min`, `.max`, `.center` and `.size`.

```python
expect(s.bbox.size.x, approx(20*mm, abs=0.01*mm))
```

## `s.volume`

The volume. Returns: volume.

```python
expect(s.volume > 1*cm3)
```

## `s.area`

The area of the surface. Returns: area.

```python
expect(s.area < 100*cm2)
```

## `s.center_of_mass`

The centre of mass, for a uniform density. Returns: point with `.x`, `.y` and `.z`.

```python
expect(s.center_of_mass.x, approx(0*mm, abs=0.01*mm))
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
w = param("width", 40*mm, min=20*mm, max=120*mm)
```

## `part(name, solid, material=None)`

Names a solid as a result of the script. The material is free text. Returns: None.

| Parameter | Takes | Default |
|---|---|---|
| `name` | string | required |
| `solid` | solid | required |
| `material` | string | none |

```python
part("bracket", s, material="aluminium_6061")
```

## `expect(actual, expected=None, message=None)`

Reports an error if `actual` is not true, or not equal to `expected`. Compare measured values with `approx`. A condition may have its message second. Returns: None.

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
