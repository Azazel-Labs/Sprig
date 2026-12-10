extends SprigView
## The game's side of the demo page: Sprig reports the buttons pressed by id, and the game writes back.
## (No _ready or _process here: a script's would replace SprigView's own.)

var presses := 0


func _on_activated(id: String) -> void:
	match id:
		"press":
			presses += 1
			set_element_text("count", "Pressed %d %s" % [presses, "time" if presses == 1 else "times"])
		"spin":
			var cube := get_node("../../Scene/Cube")
			cube.spinning = not cube.spinning
			set_element_class("spin", "on", cube.spinning)
