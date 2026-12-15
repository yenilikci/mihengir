# A manifold block: a gallery from end to end, and ports that open into it.
PI = 3.141592653589793

ports = param("ports", 3, min=1, max=5)
gallery_d = param("gallery_d", 14*mm, min=11*mm, max=20*mm)
port_d = param("port_d", 8*mm, min=4*mm, max=10*mm)

side, pitch = 32*mm, 24*mm
length = ports*pitch + 8*mm

block = box(length, side, side)
gallery = cylinder(h=length + 2*mm, d=gallery_d).rotate("y", 90*deg)
# A port ends on the axis of the gallery.
port = cylinder(h=side/2 + 1*mm, d=port_d).move(z=side/4 + 0.5*mm)
ports_x = [(i - (ports - 1)/2)*pitch for i in range(ports)]
manifold = block - gallery - [port.move(x=x) for x in ports_x]

part("manifold", manifold, material="aluminium_7075")
drilled = length*side*side - PI/4*gallery_d*gallery_d*length
expect((block - gallery).volume, approx(drilled, rel=0.000001), "without the ports")
# A port removes more than up to the top of the gallery, and less than to its axis.
port_area = PI/4*port_d*port_d
expect(manifold.volume < drilled - ports*port_area*(side - gallery_d)/2, "ports are open")
expect(manifold.volume > drilled - ports*port_area*side/2, "ports end in the gallery")
