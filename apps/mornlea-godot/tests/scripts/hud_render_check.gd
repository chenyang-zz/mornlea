extends SceneTree

# Use a rendering backend on an isolated display. The dummy headless renderer
# has no framebuffer. All reads below are confined to this project's viewport.
# Horizon 5c0aadc, GuiSize auto, no forced Unicode, hotbar_origin in screen pixels.
const WINDOWS := [
	[640, 360, 1, 229, 338], [960, 540, 2, 298, 496],
	[1024, 768, 3, 240, 702], [1280, 720, 3, 366, 654],
	[1281, 721, 3, 366, 657], [1366, 768, 3, 411, 702],
	[1600, 900, 3, 528, 834], [1920, 1080, 4, 596, 992]
]
var canvas: Control
var inventory := {"selected": 4, "hotbar": []}
var failures: Array[String] = []


func _initialize() -> void:
	_run.call_deferred()


func _check(ok: bool, message: String) -> void:
	if not ok:
		failures.append(message)
		push_error(message)


func _capture() -> Image:
	await process_frame
	await RenderingServer.frame_post_draw
	return root.get_texture().get_image()


func _run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("A render target is required. Run on a virtual display.")
		quit(1)
		return
	var backdrop := ColorRect.new()
	backdrop.color = Color("#253243")
	backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	root.add_child(backdrop)
	canvas = load("res://features/ui/hud/canvas.tscn").instantiate()
	root.add_child(canvas)
	for i in 9:
		inventory.hotbar.append({"item": 0, "count": 0, "durability": 0})
	for row in WINDOWS:
		var window := Vector2i(row[0], row[1])
		root.size = window
		await process_frame
		await process_frame
		for slot in 9:
			inventory.selected = slot
			_check(canvas.call("apply_hud", {"inventory": inventory}), "Hotbar rejected")
			var frame := await _capture()
			_check(frame.get_size() == window, "Stretched framebuffer at %s" % window)
			if frame.get_size() != window:
				break
			var scale: int = row[2]
			var x: int = row[3] + (20 * slot - 1) * scale
			var y: int = row[4] - scale
			var width := 24 * scale
			var bg := frame.get_pixel(0, 0)
			# Check the top row of the outline and one outside pixel per side.
			_check(
				frame.get_pixel(x, y) != bg and frame.get_pixel(x + width - 1, y) != bg
				and frame.get_pixel(x - 1, y) == bg and frame.get_pixel(x + width, y) == bg
				and frame.get_pixel(x, y - 1) == bg,
				"Selection bounds at %s, slot %d" % [window, slot + 1]
			)
			if slot == 4:
				x = row[3]
				y = row[4]
				var right := x + 182 * scale
				_check(
					frame.get_pixel(x, y) != bg and frame.get_pixel(right - 1, y) != bg
					and frame.get_pixel(x - 1, y) == bg and frame.get_pixel(right, y) == bg
					and frame.get_pixel(x, y - 1) == bg
					and frame.get_pixel(x, window.y - 1) != bg,
					"Panel bounds at %s" % window
				)
	root.size = Vector2i(1280, 720)
	await process_frame
	await process_frame
	for color in [Color("#39607e"), Color("#e63373")]:
		backdrop.color = color
		var frame := await _capture()
		var ink := frame.get_pixel(640, 358)
		var bg := frame.get_pixel(0, 0)
		_check(
			absf(ink.r + bg.r - 1.) < 0.01 and absf(ink.g + bg.g - 1.) < 0.01
			and absf(ink.b + bg.b - 1.) < 0.01,
			"Reticle did not invert the current backdrop"
		)
	# A rejected change preserves the current layer. Clearing it restores
	# the startup source, including any local artwork.
	var probe := Vector2i(370, 660)
	var initial := (await _capture()).get_pixelv(probe)
	var image := Image.create_empty(8, 8, false, Image.FORMAT_RGBA8)
	image.fill(Color.MAGENTA)
	var custom := ImageTexture.create_from_image(image)
	_check(canvas.call("set_hud_sprites", {"hotbar": custom}), "Override rejected")
	_check((await _capture()).get_pixelv(probe) == Color.MAGENTA, "Override not rendered")
	image.fill(Color.CYAN)
	var invalid := {"hotbar": ImageTexture.create_from_image(image), "unknown": custom}
	_check(not canvas.call("set_hud_sprites", invalid), "Invalid set accepted")
	_check((await _capture()).get_pixelv(probe) == Color.MAGENTA, "Rejected layer replaced the HUD")
	_check(canvas.call("set_hud_sprites", {}), "Reset rejected")
	_check((await _capture()).get_pixelv(probe) == initial, "Startup texture lost on reset")
	if failures.is_empty():
		print("HUD raster passed: 8 windows, 72 selection positions, 2 reticle backgrounds.")
	quit(0 if failures.is_empty() else 1)
