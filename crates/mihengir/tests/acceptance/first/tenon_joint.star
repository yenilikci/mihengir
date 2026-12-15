post = box(60, 60, 200) - box(31, 20.4, 60.4).move(x=30 - 30 + 15.5)
bar = box(150, 40, 80).move(x=30 + 75)
tenon = box(30.5, 20, 60).move(x=30 - 29.5 + 15.25)
rail = bar + tenon
part("post", post, material="oak")
part("rail", rail, material="oak")
expect((post & rail).volume, 0*mm3)
