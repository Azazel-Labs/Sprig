extends MeshInstance3D
## Turns the cube, so there's something moving under the page.

var spinning := true


func _process(delta: float) -> void:
	if spinning:
		rotate_y(delta * 0.8)
		rotate_x(delta * 0.3)
